//! Watching of the listed files and folders for changes on disk.
//!
//! The raw events of the platforms differ: FSEvents on macOS reports a
//! change of a file as a creation, and a rename only for the new path; the
//! backend can report only a removed folder. Path hints start a sync;
//! snapshots supply the change kinds:
//!
//! 1. The watcher computes the folders to watch from the disk as it is now:
//!    each source folder that exists, the nearest existing ancestor of a
//!    source folder that does not exist, the parent folder of each source
//!    file, and the folder of the target of each listed symlink.
//! 2. It adds and removes backend watches until they match. A folder that
//!    was removed and created again has a new identity and gets a new watch.
//!    A folder that the backend refuses is replaced by its nearest ancestor
//!    that the backend accepts.
//! 3. It takes a snapshot of the listed files with their size and
//!    modification time and resolved target, and compares the snapshots.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};

mod mailbox;
use mailbox::{Mailbox, Pending};
pub use mailbox::{QueueStatistics, WatchEvents};

use super::ScanOptions;
use super::detect::scan_skips;
use super::patterns::NamePatterns;
use super::scan::{ScanEntry, scan_folder};
use super::sources::{Sources, Target, path_key, resolve, split_file};

/// The coalescing interval from the first pending native event.
pub const DEBOUNCE: Duration = Duration::from_millis(500);

/// The largest number of rounds of one sync.
///
/// The folders to watch come from the disk, so the first round watches all
/// levels of folders that were created together, for example by `mkdir -p`.
/// The second round only confirms the watches. A third round is necessary
/// when the disk changes during a round, or when a folder disappears before
/// its watch and its ancestor takes its place. When the rounds end, the next
/// batch continues the sync.
const MAX_SYNC_ROUNDS: usize = 4;

/// One change on disk.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    /// A file appeared: it was created, or a file was renamed to this path.
    Added(PathBuf),
    /// The size, modification time or resolved target changed. A file that a
    /// save replaced is also changed.
    Changed(PathBuf),
    /// A file disappeared: it was removed, renamed away from this path, or
    /// its folder was removed.
    Removed(PathBuf),
    /// Event details were lost, exceeded a bound or were uncertain. Scan again.
    Rescan,
}

/// A running watch. Dropping it stops the watch and waits until its thread
/// ends. Stop discards queued changes and disconnects the receiver before
/// the join. A current OS call can delay the join.
pub struct Watcher {
    input: Arc<Mailbox<PathBuf>>,
    delivery: Arc<Mailbox<Change>>,
    worker: Option<JoinHandle<()>>,
}

/// Metadata-only observations of the existing ingress and delivery queues.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchStatisticsSnapshot {
    pub ingress: QueueStatistics,
    pub delivery: QueueStatistics,
}

/// A read-only observer that remains usable after watch shutdown.
#[derive(Clone)]
pub struct WatchStatistics {
    input: Arc<Mailbox<PathBuf>>,
    delivery: Arc<Mailbox<Change>>,
}
impl fmt::Debug for WatchStatistics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WatchStatistics").finish_non_exhaustive()
    }
}
impl WatchStatistics {
    pub fn snapshot(&self) -> WatchStatisticsSnapshot {
        WatchStatisticsSnapshot {
            ingress: self.input.statistics(),
            delivery: self.delivery.statistics(),
        }
    }
}
impl Watcher {
    pub fn statistics(&self) -> WatchStatistics {
        WatchStatistics {
            input: Arc::clone(&self.input),
            delivery: Arc::clone(&self.delivery),
        }
    }
}

impl fmt::Debug for Watcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Watcher").finish_non_exhaustive()
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.input.close();
        self.delivery.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// The watch backend of the platform.
type Backend = RecommendedWatcher;

/// An error that stops the start of a watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchError {
    /// What went wrong.
    pub kind: WatchErrorKind,
    /// The path that the error is about, if the system names one.
    pub path: Option<PathBuf>,
}

/// The kind of a [`WatchError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchErrorKind {
    /// The system limit of watches is reached.
    TooManyWatches,
    /// An IO error.
    Io(io::ErrorKind),
    /// Another error of the watch backend.
    Other,
}

impl fmt::Display for WatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self.kind {
            WatchErrorKind::TooManyWatches => "the system limit of watches is reached".to_owned(),
            WatchErrorKind::Io(kind) => kind.to_string(),
            WatchErrorKind::Other => "the watch backend failed".to_owned(),
        };
        match &self.path {
            Some(path) => write!(f, "cannot watch {}: {reason}", path.display()),
            None => write!(f, "cannot start the watch: {reason}"),
        }
    }
}

impl std::error::Error for WatchError {}

impl From<notify::Error> for WatchError {
    fn from(error: notify::Error) -> Self {
        let kind = match &error.kind {
            notify::ErrorKind::MaxFilesWatch => WatchErrorKind::TooManyWatches,
            notify::ErrorKind::Io(io_error) => WatchErrorKind::Io(io_error.kind()),
            notify::ErrorKind::PathNotFound => WatchErrorKind::Io(io::ErrorKind::NotFound),
            _ => WatchErrorKind::Other,
        };
        Self {
            kind,
            path: error.paths.first().cloned(),
        }
    }
}

/// Start to watch the files and folders of `sources` and return the watch
/// and the receiver of its changes.
///
/// The sources resolve as in [`discover`](super::discover), and the changes
/// cover the files that `discover` lists: each source file, and the files
/// that a scan of each source folder lists with the same rules (depth,
/// skipped folders, ignore patterns, size limit, binary files, one key per
/// file). A change
/// has the path of the listing: a symlink reports changes of its target
/// under the path of the link.
///
/// A source folder that does not exist yet, or that is removed later, is
/// covered through its nearest existing ancestor. When it appears, its files
/// arrive as [`Change::Added`]. When it is removed, each of its files gives
/// [`Change::Removed`].
///
/// A folder that the user may not watch, for example a folder without read
/// permission, does not stop the watch. Its nearest ancestor that the
/// backend accepts is watched in its place, and the other sources are
/// watched as usual. The watcher tries the folder again when an event names
/// it or one of its ancestors, for example after a change of permissions.
/// [`discover`](super::discover) lists such a folder or file as
/// [`Class::Unreadable`](super::Class::Unreadable).
///
/// Changes arrive after the first-event [`DEBOUNCE`] window. Overflow or
/// uncertain input gives [`Change::Rescan`]. A rename gives
/// [`Change::Removed`] for the old path and [`Change::Added`] for the new path.
///
/// # Errors
///
/// Returns [`WatchError`] when the watch backend cannot start, when it
/// rejects a folder for another reason than a missing folder or a missing
/// permission (for example the system limit of watches), or when the thread
/// of the watch cannot start.
pub fn watch(
    sources: &Sources,
    options: &ScanOptions,
) -> Result<(Watcher, WatchEvents), WatchError> {
    watch_with_files(sources, options, &[])
}

/// Watch resolved sources plus retained open disk paths.
///
/// Extra paths are appended after source resolution. They do not replace
/// environment or default sources. Scan limits and alias rules stay the same.
///
/// # Errors
/// Returns the same startup errors as [`watch`].
pub fn watch_with_files(
    sources: &Sources,
    options: &ScanOptions,
    additional_open_paths: &[PathBuf],
) -> Result<(Watcher, WatchEvents), WatchError> {
    watch_groups_with_files(
        std::slice::from_ref(sources),
        options,
        additional_open_paths,
    )
}

/// Watch ordered additive groups and retained paths after source resolution.
/// Each group keeps its source, ignore and fallback rules.
///
/// # Errors
/// Returns the same startup errors as [`watch`].
pub fn watch_groups_with_files(
    groups: &[Sources],
    options: &ScanOptions,
    additional_open_paths: &[PathBuf],
) -> Result<(Watcher, WatchEvents), WatchError> {
    let targets: Vec<_> = groups.iter().flat_map(resolve).collect();
    let mut plan = Plan::new(&targets, options);
    plan.files.extend_from_slice(additional_open_paths);
    if groups.len() > 1 {
        let mut ordered = targets;
        ordered.extend(
            additional_open_paths
                .iter()
                .cloned()
                .map(|path| Target::File {
                    path,
                    origin: super::Origin::File,
                }),
        );
        plan.ordered = Some(ordered);
    }
    let mut state = State::new(plan);
    let input = Arc::clone(&state.input);
    let callback = Arc::clone(&input);
    let mut backend = Backend::new(move |result| callback.hint(result), core_config())?;
    state.start(&mut backend)?;
    let delivery = Arc::new(Mailbox::new());
    let output = Arc::clone(&delivery);
    let worker = std::thread::Builder::new()
        .name("kubesmith-watch".to_owned())
        .spawn(move || run(backend, state, &output))
        .map_err(|error| WatchError {
            kind: WatchErrorKind::Io(error.kind()),
            path: None,
        })?;
    let receiver = WatchEvents {
        mailbox: Arc::clone(&delivery),
    };
    Ok((
        Watcher {
            input,
            delivery,
            worker: Some(worker),
        },
        receiver,
    ))
}

fn core_config() -> Config {
    Config::default().with_event_kinds(EventKindMask::CORE)
}

/// Process one active sync and one bounded pending window until stop.
fn run(mut backend: Backend, mut state: State, changes: &Mailbox<Change>) {
    while let Some(window) = state.input.take(None) {
        let result = state.handle(window, &mut backend);
        if state.stopped() {
            break;
        }
        changes.add(result, false);
    }
    changes.close();
}

/// The watched files and folders, and the rules of the folder scan.
#[derive(Debug, Clone)]
struct Plan {
    ordered: Option<Vec<Target>>,
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
    max_depth: usize,
    size_limit: u64,
    ignore: NamePatterns,
}

impl Plan {
    /// Return the plan for `targets` with the scan rules of `options`.
    fn new(targets: &[Target], options: &ScanOptions) -> Self {
        let mut plan = Self {
            ordered: None,
            files: Vec::new(),
            folders: Vec::new(),
            max_depth: options.max_depth,
            size_limit: options.size_limit,
            ignore: options.ignore_patterns.clone(),
        };
        for target in targets {
            match target {
                Target::File { path, .. } => plan.files.push(path.clone()),
                Target::Folder { path, .. } => plan.folders.push(path.clone()),
            }
        }
        plan
    }

    /// Return the listed files that exist now, with their fingerprints.
    ///
    /// A grouped plan keeps target order. Otherwise source files come first,
    /// then the files of each folder. A file over the size limit, a binary file or an ignored
    /// entry of a scan is left out. A file is listed once, with its first spelling.
    fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::new();
        let mut keys = HashSet::new();
        if let Some(targets) = &self.ordered {
            for target in targets {
                match target {
                    Target::File { path, .. } => {
                        insert_once(&mut snapshot, &mut keys, path.clone())
                    }
                    Target::Folder { path, .. } => self.scan_into(path, &mut snapshot, &mut keys),
                }
            }
        } else {
            for file in &self.files {
                insert_once(&mut snapshot, &mut keys, file.clone());
            }
            for folder in &self.folders {
                self.scan_into(folder, &mut snapshot, &mut keys);
            }
        }
        snapshot
    }

    fn scan_into(&self, folder: &Path, snapshot: &mut Snapshot, keys: &mut HashSet<PathBuf>) {
        for entry in scan_folder(folder, self.max_depth, &self.ignore).unwrap_or_default() {
            if let ScanEntry::File(path) = entry
                && !keys.contains(&path_key(&path))
                && !scan_skips(&path, self.size_limit)
            {
                insert_once(snapshot, keys, path);
            }
        }
    }

    /// Return the folders to watch now for this plan and the files of
    /// `snapshot`.
    ///
    /// A source folder is watched when it exists; recursively when the scan
    /// depth is larger than 1. A source folder that does not exist is
    /// covered by its nearest existing ancestor. A source file is covered by
    /// its parent folder, or by the nearest existing ancestor of that
    /// folder. A symlink in `snapshot` also needs the folder of its target.
    fn desired_watches(&self, snapshot: &Snapshot) -> Watches {
        let mut watches = Watches::new();
        for file in &self.files {
            if let Some((parent, _)) = split_file(file) {
                add_watch(
                    &mut watches,
                    nearest_folder(parent),
                    RecursiveMode::NonRecursive,
                );
            }
        }
        if self.max_depth > 0 {
            let mode = if self.max_depth > 1 {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            for folder in &self.folders {
                if folder.is_dir() {
                    add_watch(&mut watches, folder.clone(), mode);
                } else {
                    add_watch(
                        &mut watches,
                        nearest_folder(folder),
                        RecursiveMode::NonRecursive,
                    );
                }
            }
        }
        for path in snapshot.keys() {
            if let Some(folder) = link_target_folder(path) {
                add_watch(&mut watches, folder, RecursiveMode::NonRecursive);
            }
        }
        watches
    }
}

/// Insert `path` with its fingerprint into `snapshot` when the file exists
/// and no file with the same key is there.
fn insert_once(snapshot: &mut Snapshot, keys: &mut HashSet<PathBuf>, path: PathBuf) {
    let Some(fingerprint) = Fingerprint::of(&path) else {
        return;
    };
    if keys.insert(path_key(&path)) {
        snapshot.insert(path, fingerprint);
    }
}

/// Return `path` when it is a folder, or else its nearest ancestor that is a
/// folder. A relative path without such an ancestor gives `.`.
fn nearest_folder(path: &Path) -> PathBuf {
    path.ancestors()
        .find(|ancestor| !ancestor.as_os_str().is_empty() && ancestor.is_dir())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Return the folder of the canonical target of the symlink at `path`, or
/// `None` when `path` is not a symlink or its target cannot be resolved.
fn link_target_folder(path: &Path) -> Option<PathBuf> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.file_type().is_symlink() {
        return None;
    }
    let target = std::fs::canonicalize(path).ok()?;
    target.parent().map(Path::to_path_buf)
}

/// Add a watch of `folder` in `mode` to `watches`. A recursive watch wins
/// over a non-recursive watch of the same folder.
fn add_watch(watches: &mut Watches, folder: PathBuf, mode: RecursiveMode) {
    let identity = folder_identity(&folder);
    watches
        .entry(folder)
        .and_modify(|spec| {
            if mode == RecursiveMode::Recursive {
                spec.mode = RecursiveMode::Recursive;
            }
        })
        .or_insert(WatchSpec { mode, identity });
}

/// The identity of a folder on disk. A folder that was removed and created
/// again has a new identity.
type FolderIdentity = (u64, u64);

/// Return the device and inode numbers of the folder at `path`.
#[cfg(unix)]
fn folder_identity(path: &Path) -> Option<FolderIdentity> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.dev(), metadata.ino()))
}

/// Return `None`: the standard library has no stable folder identity on
/// this platform.
#[cfg(not(unix))]
fn folder_identity(_path: &Path) -> Option<FolderIdentity> {
    None
}

/// How one folder is watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WatchSpec {
    mode: RecursiveMode,
    identity: Option<FolderIdentity>,
}

/// The watched folders.
type Watches = BTreeMap<PathBuf, WatchSpec>;

/// Return the folders to unwatch and the folders to watch, so that the
/// watches `current` become `desired`. A folder with another mode or another
/// identity is in both lists.
fn watch_diff(current: &Watches, desired: &Watches) -> (Vec<PathBuf>, Vec<(PathBuf, WatchSpec)>) {
    let stale = current
        .iter()
        .filter(|(path, spec)| desired.get(*path) != Some(*spec))
        .map(|(path, _)| path.clone())
        .collect();
    let missing = desired
        .iter()
        .filter(|(path, spec)| current.get(*path) != Some(*spec))
        .map(|(path, spec)| (path.clone(), *spec))
        .collect();
    (stale, missing)
}

/// Return true when `error` means that the user may not watch the path.
fn is_refused(error: &notify::Error) -> bool {
    matches!(&error.kind, notify::ErrorKind::Io(io_error) if io_error.kind() == io::ErrorKind::PermissionDenied)
}

/// Return true when `error` means that the path to watch is gone or is not
/// a folder.
fn is_not_found(error: &notify::Error) -> bool {
    match &error.kind {
        notify::ErrorKind::PathNotFound => true,
        notify::ErrorKind::Io(io_error) => matches!(
            io_error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
        _ => false,
    }
}

/// The resolved target, size and modification time of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fingerprint {
    real_path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

impl Fingerprint {
    /// Return the fingerprint of the file at `path`, or `None` when the
    /// file does not exist or its metadata cannot be read. The check
    /// follows symlinks.
    fn of(path: &Path) -> Option<Self> {
        let real_path = std::fs::canonicalize(path).ok()?;
        let metadata = std::fs::metadata(&real_path).ok()?;
        Some(Self {
            real_path,
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// The listed files that exist at one time, with their fingerprints.
type Snapshot = BTreeMap<PathBuf, Fingerprint>;

/// A folder that the backend refused to watch, and the ancestor that is
/// watched in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    spec: WatchSpec,
    fallback: Option<PathBuf>,
}

/// The plan, the backend watches, the refused folders and the snapshot of
/// the last sync.
struct State {
    plan: Plan,
    watches: Watches,
    refused: BTreeMap<PathBuf, Refusal>,
    known: Snapshot,
    input: Arc<Mailbox<PathBuf>>,
    #[cfg(test)]
    after_snapshot: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl State {
    /// Return the state of `plan` with no watches and an empty snapshot.
    fn new(plan: Plan) -> Self {
        Self {
            plan,
            watches: Watches::new(),
            refused: BTreeMap::new(),
            known: Snapshot::new(),
            input: Arc::new(Mailbox::new()),
            #[cfg(test)]
            after_snapshot: None,
        }
    }

    /// Add the first watches and take the first snapshot.
    fn start(&mut self, backend: &mut Backend) -> Result<(), notify::Error> {
        self.known = self.sync(backend)?;
        Ok(())
    }

    fn stopped(&self) -> bool {
        self.input.closed.load(Ordering::Acquire)
    }

    fn snapshot(&self) -> Snapshot {
        let snapshot = self.plan.snapshot();
        #[cfg(test)]
        if let Some(hook) = &self.after_snapshot {
            hook();
        }
        snapshot
    }

    /// Rebuild uncertain registrations, then compare the disk snapshots.
    fn handle(&mut self, window: Pending<PathBuf>, backend: &mut Backend) -> Vec<Change> {
        if self.stopped() {
            return Vec::new();
        }
        if window.rescan {
            let watches = std::mem::take(&mut self.watches);
            self.refused.clear();
            for path in watches.keys() {
                if self.stopped() {
                    return Vec::new();
                }
                let _ = backend.unwatch(path);
            }
        } else {
            self.forget_watches(window.paths.iter(), backend);
        }
        let (now, lost) = match self.sync(backend) {
            Ok(now) => (now, window.rescan),
            Err(_) if !self.stopped() => (self.snapshot(), true),
            Err(_) => return Vec::new(),
        };
        if self.stopped() {
            return Vec::new();
        }
        let changes = if lost {
            vec![Change::Rescan]
        } else {
            compare(&self.known, &now)
        };
        self.known = now;
        changes
    }

    /// Unwatch each watched folder that is one of `paths`, so that the next
    /// sync watches it again when it exists. An event names a watched folder
    /// when the folder itself was removed, replaced or changed. A folder
    /// that was removed and created again can get the same identity, but
    /// its old watch is dead.
    ///
    /// Also forget each refusal of a folder that is one of `paths` or below
    /// one of them, so that the next sync tries the folder again, for
    /// example after a change of its permissions.
    fn forget_watches<'a>(
        &mut self,
        paths: impl Iterator<Item = &'a PathBuf>,
        backend: &mut Backend,
    ) {
        for path in paths {
            if self.stopped() {
                break;
            }
            if self.watches.remove(path).is_some() {
                // The watch of a removed folder can be gone already.
                let _ = backend.unwatch(path);
            }
            self.refused.retain(|folder, _| !folder.starts_with(path));
        }
    }

    /// Make the backend watches match the disk and return a new snapshot.
    ///
    /// # Errors
    ///
    /// Returns the error of the backend when it cannot watch a folder that
    /// exists.
    fn sync(&mut self, backend: &mut Backend) -> Result<Snapshot, notify::Error> {
        for _ in 0..MAX_SYNC_ROUNDS {
            if self.stopped() {
                return Ok(Snapshot::new());
            }
            let now = self.snapshot();
            if self.stopped() {
                return Ok(now);
            }
            let desired = self.with_fallbacks(self.plan.desired_watches(&now));
            if desired == self.watches {
                return Ok(now);
            }
            self.apply(&desired, backend)?;
        }
        if self.stopped() {
            return Ok(Snapshot::new());
        }
        Ok(self.snapshot())
    }

    /// Return `desired` with each refused folder replaced by the ancestor
    /// that is watched in its place. A refusal of a folder that `desired`
    /// no longer holds, or holds with another mode or identity, is dropped.
    fn with_fallbacks(&mut self, desired: Watches) -> Watches {
        self.refused
            .retain(|folder, refusal| desired.get(folder) == Some(&refusal.spec));
        let mut effective = desired;
        for (folder, refusal) in &self.refused {
            effective.remove(folder);
            if let Some(fallback) = &refusal.fallback {
                add_watch(
                    &mut effective,
                    fallback.clone(),
                    RecursiveMode::NonRecursive,
                );
            }
        }
        effective
    }

    /// Unwatch the stale folders and watch the missing folders of `desired`.
    fn apply(&mut self, desired: &Watches, backend: &mut Backend) -> Result<(), notify::Error> {
        let (stale, missing) = watch_diff(&self.watches, desired);
        for folder in stale {
            if self.stopped() {
                return Ok(());
            }
            // The watch of a removed folder can be gone already.
            let _ = backend.unwatch(&folder);
            self.watches.remove(&folder);
        }
        for (folder, spec) in missing {
            if self.stopped() {
                return Ok(());
            }
            self.watch_or_ancestor(folder, spec, backend)?;
        }
        Ok(())
    }

    /// Watch `folder`. When it is gone or the user may not watch it, watch
    /// its nearest ancestor that the backend accepts instead. A refused
    /// folder is kept as a refusal until an event names it or an ancestor.
    fn watch_or_ancestor(
        &mut self,
        folder: PathBuf,
        spec: WatchSpec,
        backend: &mut Backend,
    ) -> Result<(), notify::Error> {
        match backend.watch(&folder, spec.mode) {
            Ok(()) => {
                self.watches.insert(folder, spec);
                Ok(())
            }
            Err(error) if is_not_found(&error) || is_refused(&error) => {
                let fallback = self.watch_nearest_ancestor(&folder, backend);
                if is_refused(&error) {
                    self.refused.insert(folder, Refusal { spec, fallback });
                }
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// Return the nearest ancestor of `folder` that is watched already, or
    /// watch the nearest ancestor that the backend accepts and return it.
    fn watch_nearest_ancestor(&mut self, folder: &Path, backend: &mut Backend) -> Option<PathBuf> {
        for ancestor in folder.ancestors().skip(1) {
            if self.stopped() {
                return None;
            }
            if ancestor.as_os_str().is_empty() {
                return None;
            }
            if self.watches.contains_key(ancestor) {
                return Some(ancestor.to_path_buf());
            }
            if backend.watch(ancestor, RecursiveMode::NonRecursive).is_ok() {
                let spec = WatchSpec {
                    mode: RecursiveMode::NonRecursive,
                    identity: folder_identity(ancestor),
                };
                self.watches.insert(ancestor.to_path_buf(), spec);
                return Some(ancestor.to_path_buf());
            }
        }
        None
    }
}

/// Compare the snapshots `before` and `after` and return the changes.
///
/// A path only in `after` is [`Change::Added`], a path only in `before` is
/// [`Change::Removed`], and a path in both with another fingerprint is
/// [`Change::Changed`]. The removals come first, then the additions, then
/// the changes, each group in path order.
fn compare(before: &Snapshot, after: &Snapshot) -> Vec<Change> {
    let removed = before
        .keys()
        .filter(|path| !after.contains_key(*path))
        .map(|path| Change::Removed(path.clone()));
    let added = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .map(|path| Change::Added(path.clone()));
    let changed = after
        .iter()
        .filter(|(path, fingerprint)| {
            before
                .get(*path)
                .is_some_and(|earlier| earlier != *fingerprint)
        })
        .map(|(path, _)| Change::Changed(path.clone()));
    removed.chain(added).chain(changed).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::Origin;
    use crate::discovery::test_support::TempFolder;
    use notify::event::Flag;
    use notify::{Event, EventKind};
    use std::sync::mpsc;
    use std::time::Instant;

    /// The longest time a watcher test waits for its changes.
    const TIME_LIMIT: Duration = Duration::from_secs(10);

    fn fingerprint(len: u64) -> Fingerprint {
        Fingerprint {
            real_path: PathBuf::from("/fixture"),
            len,
            modified: Some(SystemTime::UNIX_EPOCH),
        }
    }

    fn snapshot(entries: &[(&str, Fingerprint)]) -> Snapshot {
        entries
            .iter()
            .map(|(path, fingerprint)| (PathBuf::from(path), fingerprint.clone()))
            .collect()
    }

    fn plan(files: &[PathBuf], folders: &[PathBuf], max_depth: usize) -> Plan {
        Plan {
            ordered: None,
            files: files.to_vec(),
            folders: folders.to_vec(),
            max_depth,
            size_limit: 1024,
            ignore: NamePatterns::default(),
        }
    }

    fn spec(path: &Path, mode: RecursiveMode) -> WatchSpec {
        WatchSpec {
            mode,
            identity: folder_identity(path),
        }
    }

    #[test]
    fn compare_gives_removed_added_and_changed_by_fingerprint() {
        let before = snapshot(&[
            ("/w/same", fingerprint(1)),
            ("/w/edited", fingerprint(1)),
            ("/w/old", fingerprint(1)),
        ]);
        let after = snapshot(&[
            ("/w/same", fingerprint(1)),
            ("/w/edited", fingerprint(2)),
            ("/w/new", fingerprint(1)),
        ]);
        assert_eq!(
            compare(&before, &after),
            vec![
                Change::Removed(PathBuf::from("/w/old")),
                Change::Added(PathBuf::from("/w/new")),
                Change::Changed(PathBuf::from("/w/edited")),
            ]
        );
    }

    #[test]
    fn compare_sees_a_new_modification_time_as_a_change() {
        let before = snapshot(&[("/w/a", fingerprint(1))]);
        let later = Fingerprint {
            real_path: PathBuf::from("/fixture"),
            len: 1,
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1)),
        };
        let after = snapshot(&[("/w/a", later)]);
        assert_eq!(
            compare(&before, &after),
            vec![Change::Changed(PathBuf::from("/w/a"))]
        );
    }

    #[test]
    fn existing_folder_is_watched_with_mode_by_depth() {
        let folder = TempFolder::new();
        let kube = folder.folder("kube");
        let shallow = plan(&[], std::slice::from_ref(&kube), 1);
        assert_eq!(
            shallow.desired_watches(&Snapshot::new()),
            Watches::from([(kube.clone(), spec(&kube, RecursiveMode::NonRecursive))])
        );
        let deep = plan(&[], std::slice::from_ref(&kube), 2);
        assert_eq!(
            deep.desired_watches(&Snapshot::new()),
            Watches::from([(kube.clone(), spec(&kube, RecursiveMode::Recursive))])
        );
        let none = plan(&[], &[kube], 0);
        assert!(none.desired_watches(&Snapshot::new()).is_empty());
    }

    #[test]
    fn missing_folder_is_covered_by_its_nearest_existing_ancestor() {
        let folder = TempFolder::new();
        let base = folder.folder("base");
        let missing = base.join("a/b/.kube");
        let watches = plan(&[], &[missing], 3).desired_watches(&Snapshot::new());
        assert_eq!(
            watches,
            Watches::from([(base.clone(), spec(&base, RecursiveMode::NonRecursive))])
        );
    }

    #[test]
    fn file_is_covered_by_its_parent_or_the_nearest_existing_ancestor() {
        let folder = TempFolder::new();
        let home = folder.folder("home");
        let files = [home.join("config"), home.join("missing/deeper/config")];
        let watches = plan(&files, &[], 1).desired_watches(&Snapshot::new());
        assert_eq!(
            watches,
            Watches::from([(home.clone(), spec(&home, RecursiveMode::NonRecursive))])
        );
    }

    #[test]
    fn recursive_watch_wins_over_parent_of_a_file() {
        let folder = TempFolder::new();
        let kube = folder.folder("kube");
        let watches = plan(&[kube.join("config")], std::slice::from_ref(&kube), 3)
            .desired_watches(&Snapshot::new());
        assert_eq!(
            watches,
            Watches::from([(kube.clone(), spec(&kube, RecursiveMode::Recursive))])
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_file_adds_the_folder_of_its_target() {
        let folder = TempFolder::new();
        let target = folder.write("dotfiles/kube/config", "kind: Config\n");
        let kube = folder.folder("home/.kube");
        let link = kube.join("config");
        std::os::unix::fs::symlink("../../dotfiles/kube/config", &link).expect("symlink");
        let listed = plan(std::slice::from_ref(&link), &[], 1);
        let watches = listed.desired_watches(&listed.snapshot());
        let target_folder = std::fs::canonicalize(target.parent().expect("parent")).expect("real");
        assert_eq!(
            watches,
            Watches::from([
                (kube.clone(), spec(&kube, RecursiveMode::NonRecursive)),
                (
                    target_folder.clone(),
                    spec(&target_folder, RecursiveMode::NonRecursive)
                ),
            ])
        );
    }

    #[test]
    fn watch_diff_lists_stale_and_missing_folders() {
        let keep = WatchSpec {
            mode: RecursiveMode::NonRecursive,
            identity: Some((1, 1)),
        };
        let current = Watches::from([
            (PathBuf::from("/keep"), keep),
            (PathBuf::from("/gone"), keep),
            (PathBuf::from("/recreated"), keep),
        ]);
        let recreated = WatchSpec {
            identity: Some((1, 2)),
            ..keep
        };
        let deeper = WatchSpec {
            mode: RecursiveMode::Recursive,
            ..keep
        };
        let desired = Watches::from([
            (PathBuf::from("/keep"), keep),
            (PathBuf::from("/recreated"), recreated),
            (PathBuf::from("/new"), deeper),
        ]);
        let (stale, missing) = watch_diff(&current, &desired);
        assert_eq!(
            stale,
            vec![PathBuf::from("/gone"), PathBuf::from("/recreated")]
        );
        assert_eq!(
            missing,
            vec![
                (PathBuf::from("/new"), deeper),
                (PathBuf::from("/recreated"), recreated),
            ]
        );
    }

    #[test]
    fn snapshot_lists_each_file_once_and_skips_like_a_scan() {
        let folder = TempFolder::new();
        let config = folder.write("config", "kind: Config\n");
        let binary = folder.write("bin.dat", b"a\0b");
        folder.write("large", "#".repeat(2048));
        folder.write("cache/config", "kind: Config\n");
        folder.write("sub/deeper", "kind: Config\n");
        folder.write("other", "kind: Config\n");
        folder.folder("sub");
        let missing = folder.path().join("missing");
        let listed = plan(
            &[config.clone(), binary.clone(), missing],
            &[folder.path().join("sub/..")],
            1,
        );
        let taken = listed.snapshot();
        assert_eq!(
            taken.keys().cloned().collect::<Vec<_>>(),
            vec![binary, config, folder.path().join("sub/../other")]
        );
        assert_eq!(taken[&folder.path().join("sub/../other")].len, 13);
    }

    #[test]
    fn notify_errors_map_to_watch_error_kinds() {
        let limit = WatchError::from(
            notify::Error::new(notify::ErrorKind::MaxFilesWatch).add_path(PathBuf::from("/w")),
        );
        assert_eq!(
            limit,
            WatchError {
                kind: WatchErrorKind::TooManyWatches,
                path: Some(PathBuf::from("/w")),
            }
        );
        assert_eq!(
            limit.to_string(),
            "cannot watch /w: the system limit of watches is reached"
        );
        let missing = WatchError::from(notify::Error::path_not_found());
        assert_eq!(missing.kind, WatchErrorKind::Io(io::ErrorKind::NotFound));
        assert_eq!(missing.path, None);
        assert!(is_not_found(&notify::Error::path_not_found()));
        assert!(is_not_found(&notify::Error::io(io::Error::from(
            io::ErrorKind::NotADirectory
        ))));
        assert!(!is_not_found(&notify::Error::new(
            notify::ErrorKind::MaxFilesWatch
        )));
    }

    #[test]
    fn nearest_folder_of_relative_path_without_folder_is_dot() {
        assert_eq!(
            nearest_folder(Path::new("missing-kubesmith-x/y")),
            PathBuf::from(".")
        );
    }

    /// Collect changes from `receiver` until each change of `expected` came
    /// as often as listed or the time limit ends. Then collect for two more
    /// debounce periods, so a late or repeated change also shows. Return the
    /// changes in sorted order, with repeats.
    fn collect(receiver: &WatchEvents, expected: &[Change]) -> Vec<Change> {
        let start = Instant::now();
        let mut seen: Vec<Change> = Vec::new();
        let covers = |seen: &[Change]| {
            expected.iter().all(|change| {
                let wanted = expected.iter().filter(|other| *other == change).count();
                seen.iter().filter(|other| *other == change).count() >= wanted
            })
        };
        while !covers(&seen) {
            let Some(left) = TIME_LIMIT.checked_sub(start.elapsed()) else {
                break;
            };
            match receiver.recv_timeout(left) {
                Ok(change) => seen.push(change),
                Err(_) => break,
            }
        }
        while let Ok(change) = receiver.recv_timeout(DEBOUNCE * 2) {
            seen.push(change);
        }
        seen.sort();
        seen
    }

    /// Assert that exactly the changes of `expected` arrive, each once.
    pub(super) fn expect_changes(receiver: &WatchEvents, expected: Vec<Change>) {
        let mut expected = expected;
        expected.sort();
        assert_eq!(collect(receiver, &expected), expected);
    }

    pub(super) fn start(sources: &Sources, options: &ScanOptions) -> (Watcher, WatchEvents) {
        let started = watch(sources, options).expect("watch starts");
        // The backends need a short time before they report events.
        std::thread::sleep(Duration::from_millis(300));
        started
    }

    pub(super) fn folder_sources(folder: &Path) -> Sources {
        Sources {
            folders: vec![folder.to_path_buf()],
            ..Sources::default()
        }
    }

    pub(super) fn file_sources(file: &Path) -> Sources {
        Sources {
            files: vec![file.to_path_buf()],
            ..Sources::default()
        }
    }

    #[test]
    fn watched_folder_reports_create_change_and_remove_once_each() {
        let folder = TempFolder::new();
        let (_watcher, receiver) = start(&folder_sources(folder.path()), &ScanOptions::default());
        let path = folder.path().join("config");

        std::fs::write(&path, "kind: Config\n").expect("create");
        expect_changes(&receiver, vec![Change::Added(path.clone())]);

        std::fs::write(&path, "kind: Config\nclusters: []\n").expect("change");
        expect_changes(&receiver, vec![Change::Changed(path.clone())]);

        std::fs::remove_file(&path).expect("remove");
        expect_changes(&receiver, vec![Change::Removed(path)]);
    }

    #[test]
    fn same_size_edit_is_a_change() {
        let folder = TempFolder::new();
        let config = folder.write("config", "current-context: dev\n");
        let (_watcher, receiver) = start(&file_sources(&config), &ScanOptions::default());

        std::fs::write(&config, "current-context: prd\n").expect("edit");
        expect_changes(&receiver, vec![Change::Changed(config)]);
    }

    #[test]
    fn watched_file_reports_change_and_ignores_its_neighbours() {
        let folder = TempFolder::new();
        let config = folder.write("config", "kind: Config\n");
        let (_watcher, receiver) = start(&file_sources(&config), &ScanOptions::default());

        folder.write("neighbour", "x");
        std::fs::write(&config, "kind: Config\nusers: []\n").expect("change");
        expect_changes(&receiver, vec![Change::Changed(config)]);
    }

    #[test]
    fn watched_file_replaced_by_rename_is_changed() {
        let folder = TempFolder::new();
        let config = folder.write("config", "kind: Config\n");
        let (_watcher, receiver) = start(&file_sources(&config), &ScanOptions::default());

        let temporary = folder.write("config.tmp", "kind: Config\nusers: []\n");
        std::fs::rename(&temporary, &config).expect("replace");
        expect_changes(&receiver, vec![Change::Changed(config)]);
    }

    #[test]
    fn rename_in_watched_folder_reports_removed_and_added() {
        let folder = TempFolder::new();
        let old = folder.write("config", "kind: Config\n");
        let (_watcher, receiver) = start(&folder_sources(folder.path()), &ScanOptions::default());

        let new = folder.path().join("config.bak");
        std::fs::rename(&old, &new).expect("rename");
        expect_changes(&receiver, vec![Change::Removed(old), Change::Added(new)]);
    }

    #[test]
    fn binary_and_large_files_of_a_folder_are_not_reported() {
        let folder = TempFolder::new();
        let options = ScanOptions {
            size_limit: 100,
            ..ScanOptions::default()
        };
        let (_watcher, receiver) = start(&folder_sources(folder.path()), &options);

        folder.write("bin.dat", b"a\0b");
        folder.write("large", "#".repeat(200));
        let config = folder.write("config", "kind: Config\n");
        expect_changes(&receiver, vec![Change::Added(config)]);
    }

    #[test]
    fn ignored_files_and_folders_of_a_watched_folder_are_not_reported() {
        let folder = TempFolder::new();
        let notes = folder.write("notes.old", "kind: Config\n");
        folder.folder("archive");
        let options = ScanOptions {
            max_depth: 3,
            ignore_patterns: NamePatterns::new(&["*.old", "archive"]).expect("valid patterns"),
            ..ScanOptions::default()
        };
        let (_watcher, receiver) = start(&folder_sources(folder.path()), &options);

        std::fs::write(&notes, "kind: Config\nusers: []\n").expect("change");
        folder.write("archive/config", "kind: Config\n");
        let config = folder.write("config", "kind: Config\n");
        expect_changes(&receiver, vec![Change::Added(config)]);
    }

    #[test]
    fn deeper_watch_reports_subfolder_files_but_not_cache_files() {
        let folder = TempFolder::new();
        folder.folder("cache");
        folder.folder("team");
        let options = ScanOptions {
            max_depth: 3,
            ..ScanOptions::default()
        };
        let (_watcher, receiver) = start(&folder_sources(folder.path()), &options);

        folder.write("cache/discovery.json", "{}");
        let team = folder.write("team/config", "kind: Config\n");
        expect_changes(&receiver, vec![Change::Added(team)]);
    }

    #[test]
    fn removed_folder_reports_each_file_and_comes_back_when_created_again() {
        let parent = TempFolder::new();
        let kube = parent.folder(".kube");
        let config = parent.write(".kube/config", "kind: Config\n");
        let other = parent.write(".kube/other", "kind: Config\n");
        let (_watcher, receiver) = start(&folder_sources(&kube), &ScanOptions::default());

        std::fs::remove_dir_all(&kube).expect("remove folder");
        expect_changes(
            &receiver,
            vec![Change::Removed(config.clone()), Change::Removed(other)],
        );

        std::fs::create_dir(&kube).expect("create folder");
        std::fs::write(&config, "kind: Config\n").expect("create file");
        expect_changes(&receiver, vec![Change::Added(config.clone())]);

        std::fs::write(&config, "kind: Config\nusers: []\n").expect("edit file");
        expect_changes(&receiver, vec![Change::Changed(config)]);
    }

    #[test]
    fn folder_removed_and_created_at_once_keeps_its_watch() {
        let parent = TempFolder::new();
        let kube = parent.folder(".kube");
        let config = parent.write(".kube/config", "kind: Config\n");
        let (_watcher, receiver) = start(&folder_sources(&kube), &ScanOptions::default());

        std::fs::remove_dir_all(&kube).expect("remove folder");
        std::fs::create_dir(&kube).expect("create folder");
        std::fs::write(&config, "kind: Config\n").expect("create file");
        expect_changes(&receiver, vec![Change::Changed(config.clone())]);

        std::fs::write(&config, "kind: Config\nusers: []\n").expect("edit file");
        expect_changes(&receiver, vec![Change::Changed(config)]);
    }

    #[test]
    fn one_sync_watches_folders_nested_deeper_than_the_rounds() {
        let parent = TempFolder::new();
        let levels = ["level"; MAX_SYNC_ROUNDS + 2].join("/");
        let kube = parent.path().join(&levels).join(".kube");
        let (mut backend, batches) = test_backend();
        let mut state = State::new(plan(&[], std::slice::from_ref(&kube), 1));
        state.start(&mut backend).expect("start");
        drain(&batches);

        std::fs::create_dir_all(&kube).expect("create folders");
        let batch = batches.take(Some(TIME_LIMIT)).expect("a batch arrives");
        assert!(state.handle(batch, &mut backend).is_empty());
        assert_eq!(
            state.watches.keys().collect::<Vec<_>>(),
            vec![&kube],
            "one sync watches the new folder"
        );

        let config = kube.join("config");
        std::fs::write(&config, "kind: Config\n").expect("create file");
        let batch = batches.take(Some(TIME_LIMIT)).expect("a batch arrives");
        assert_eq!(
            state.handle(batch, &mut backend),
            vec![Change::Added(config)]
        );
    }

    #[test]
    fn folder_missing_at_start_is_watched_when_it_appears() {
        let parent = TempFolder::new();
        let kube = parent.path().join("a/b/.kube");
        let (_watcher, receiver) = start(&folder_sources(&kube), &ScanOptions::default());

        std::fs::create_dir_all(&kube).expect("create folders");
        let config = parent.write("a/b/.kube/config", "kind: Config\n");
        expect_changes(&receiver, vec![Change::Added(config.clone())]);

        std::fs::write(&config, "kind: Config\nusers: []\n").expect("edit file");
        expect_changes(&receiver, vec![Change::Changed(config)]);
    }

    #[test]
    fn default_sources_without_dot_kube_report_the_new_config_once() {
        let home = TempFolder::new();
        let sources = Sources {
            home: Some(home.path().to_path_buf()),
            ..Sources::default()
        };
        let (_watcher, receiver) = start(&sources, &ScanOptions::default());

        let config = home.write(".kube/config", "kind: Config\n");
        expect_changes(&receiver, vec![Change::Added(config)]);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_config_reports_edits_through_target_and_link() {
        let root = TempFolder::new();
        let target = root.write("dotfiles/kube/config", "kind: Config\n");
        root.folder("home/.kube");
        let link = root.path().join("home/.kube/config");
        std::os::unix::fs::symlink("../../dotfiles/kube/config", &link).expect("symlink");
        let sources = Sources {
            home: Some(root.path().join("home")),
            ..Sources::default()
        };
        let (_watcher, receiver) = start(&sources, &ScanOptions::default());

        std::fs::write(&target, "kind: Config\nusers: []\n").expect("edit target");
        expect_changes(&receiver, vec![Change::Changed(link.clone())]);

        std::fs::write(&link, "kind: Config\nclusters: []\n").expect("edit through link");
        expect_changes(&receiver, vec![Change::Changed(link)]);
    }

    #[test]
    fn file_under_two_spellings_is_reported_once() {
        let folder = TempFolder::new();
        let config = folder.write("config", "kind: Config\n");
        folder.folder("sub");
        let sources = Sources {
            files: vec![config.clone()],
            folders: vec![folder.path().join("sub/..")],
            ..Sources::default()
        };
        let (_watcher, receiver) = start(&sources, &ScanOptions::default());

        std::fs::write(&config, "kind: Config\nusers: []\n").expect("edit");
        expect_changes(&receiver, vec![Change::Changed(config)]);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_source_folders_do_not_stop_the_other_sources() {
        use std::os::unix::fs::PermissionsExt;

        let root = TempFolder::new();
        let readable = root.write("ok/config", "kind: Config\n");
        let behind_locked = root.write("home/.kube/config", "kind: Config\n");
        let home = root.path().join("home");
        let locked = root.folder("locked");
        let inside_locked = root.write("locked/config", "kind: Config\n");
        let lock = |path: &Path, mode: u32| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
        };
        lock(&home, 0o000);
        lock(&locked, 0o000);
        // The root user can read every folder. Then the test has nothing to check.
        if std::fs::read_dir(&locked).is_ok() {
            lock(&home, 0o700);
            lock(&locked, 0o700);
            return;
        }
        let sources = Sources {
            files: vec![readable.clone(), behind_locked.clone()],
            folders: vec![locked.clone()],
            ..Sources::default()
        };
        let started = watch(&sources, &ScanOptions::default());
        let unlock = || {
            lock(&home, 0o700);
            lock(&locked, 0o700);
        };
        let Ok((_watcher, receiver)) = started else {
            unlock();
            panic!("watch fails: {:?}", started.err());
        };
        std::thread::sleep(Duration::from_millis(300));

        std::fs::write(&readable, "kind: Config\nusers: []\n").expect("edit");
        expect_changes(&receiver, vec![Change::Changed(readable.clone())]);

        unlock();
        std::fs::write(&readable, "kind: Config\nclusters: []\n").expect("edit");
        expect_changes(
            &receiver,
            vec![
                Change::Added(behind_locked),
                Change::Added(inside_locked),
                Change::Changed(readable),
            ],
        );

        // Only a watch of the unlocked folder reports a new file in it.
        let new = root.write("locked/new", "kind: Config\n");
        expect_changes(&receiver, vec![Change::Added(new)]);
    }

    #[test]
    fn dropping_the_watcher_ends_its_thread() {
        let folder = TempFolder::new();
        let (watcher, receiver) = start(&folder_sources(folder.path()), &ScanOptions::default());
        // The drop runs in its own thread, so a drop that does not end fails
        // the test after the time limit instead of stopping it.
        let (done, dropped) = mpsc::channel();
        std::thread::spawn(move || {
            drop(watcher);
            let _ = done.send(());
        });
        assert_eq!(
            dropped.recv_timeout(TIME_LIMIT),
            Ok(()),
            "the drop does not end"
        );
        assert_eq!(
            receiver.recv_timeout(TIME_LIMIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    /// Return a native backend with the same bounded ingress as watch.
    pub(super) fn test_backend() -> (Backend, Arc<Mailbox<PathBuf>>) {
        let batches = Arc::new(Mailbox::new());
        let callback = Arc::clone(&batches);
        let backend = Backend::new(move |result| callback.hint(result), core_config())
            .expect("backend starts");
        (backend, batches)
    }

    pub(super) fn drain(batches: &Mailbox<PathBuf>) {
        while batches.take(Some(DEBOUNCE * 2)).is_some() {}
    }

    pub(super) fn window(result: notify::Result<Event>) -> Pending<PathBuf> {
        let input = Mailbox::new();
        input.hint(result);
        input.take(Some(DEBOUNCE * 2)).expect("window")
    }

    #[test]
    fn lost_events_and_errors_give_one_rescan_and_a_new_snapshot() {
        let folder = TempFolder::new();
        let (mut backend, _batches) = test_backend();
        let mut state = State::new(plan(&[], &[folder.path().to_path_buf()], 1));
        state.start(&mut backend).expect("start");

        folder.write("config", "kind: Config\n");
        let lost = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        let result = window(Ok(lost));
        assert_eq!(state.handle(result, &mut backend), vec![Change::Rescan]);
        // The rescan took a new snapshot, so the file is known now.
        assert!(state.handle(Pending::default(), &mut backend).is_empty());

        folder.write("other", "kind: Config\n");
        let error = window(Err(notify::Error::generic("lost")));
        assert_eq!(state.handle(error, &mut backend), vec![Change::Rescan]);
        assert!(state.handle(Pending::default(), &mut backend).is_empty());
    }

    #[test]
    fn folder_named_in_an_event_is_watched_again() {
        let folder = TempFolder::new();
        let (mut backend, batches) = test_backend();
        let mut state = State::new(plan(&[], &[folder.path().to_path_buf()], 1));
        state.start(&mut backend).expect("start");
        drain(&batches);

        // A dead watch: the backend does not watch the folder any more, but
        // the state lists it with the same identity.
        backend.unwatch(folder.path()).expect("unwatch");
        let named = Event::new(EventKind::Any).add_path(folder.path().to_path_buf());
        let result = window(Ok(named));
        assert!(state.handle(result, &mut backend).is_empty());

        let config = folder.write("config", "kind: Config\n");
        let batch = batches
            .take(Some(TIME_LIMIT))
            .expect("the folder is watched again");
        assert_eq!(
            state.handle(batch, &mut backend),
            vec![Change::Added(config)]
        );
    }

    #[test]
    fn plan_keeps_files_and_folders_of_the_targets() {
        let targets = [
            Target::File {
                path: PathBuf::from("/k/config"),
                origin: Origin::File,
            },
            Target::Folder {
                path: PathBuf::from("/k"),
                origin: Origin::Folder,
            },
        ];
        let options = ScanOptions {
            max_depth: 2,
            size_limit: 7,
            ..ScanOptions::default()
        };
        let plan = Plan::new(&targets, &options);
        assert_eq!(plan.files, vec![PathBuf::from("/k/config")]);
        assert_eq!(plan.folders, vec![PathBuf::from("/k")]);
        assert_eq!(plan.max_depth, 2);
        assert_eq!(plan.size_limit, 7);
    }

    #[test]
    fn snapshot_leaves_out_ignored_entries_but_keeps_source_files() {
        let folder = TempFolder::new();
        let explicit = folder.write("team.old", "kind: Config\n");
        let config = folder.write("config", "kind: Config\n");
        folder.write("notes.old", "kind: Config\n");
        let mut listed = plan(
            std::slice::from_ref(&explicit),
            &[folder.path().to_path_buf()],
            1,
        );
        listed.ignore = NamePatterns::new(&["*.old"]).expect("valid pattern");
        let taken = listed.snapshot();
        assert_eq!(
            taken.keys().cloned().collect::<Vec<_>>(),
            vec![config, explicit]
        );
    }
}

#[cfg(test)]
mod bounded_tests {
    use super::tests::{expect_changes, file_sources, folder_sources, start, test_backend, window};
    use super::*;
    use crate::discovery::test_support::TempFolder;
    use notify::{Event, EventKind};
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Mutex, mpsc};

    const TIME_LIMIT: Duration = Duration::from_secs(10);

    /// Run real syncs with controlled native hints and scan checkpoints.
    fn controlled_watch(plan: Plan, hook: Arc<dyn Fn() + Send + Sync>) -> (Watcher, WatchEvents) {
        let mut backend = Backend::new(|_| {}, core_config()).expect("backend");
        let mut state = State::new(plan);
        state.start(&mut backend).expect("initial sync");
        state.after_snapshot = Some(hook);
        let input = Arc::clone(&state.input);
        let delivery = Arc::new(Mailbox::new());
        let output = Arc::clone(&delivery);
        let worker = std::thread::spawn(move || run(backend, state, &output));
        let receiver = WatchEvents {
            mailbox: Arc::clone(&delivery),
        };
        (
            Watcher {
                input,
                delivery,
                worker: Some(worker),
            },
            receiver,
        )
    }

    fn hint(input: &Mailbox<PathBuf>, path: &Path) {
        input.hint(Ok(Event::new(EventKind::Any).add_path(path.to_path_buf())));
    }

    #[test]
    fn burst_during_delayed_scan_collapses_and_followup_hints_survive() {
        let folder = TempFolder::new();
        let config = folder.write("config", "kind: Config\n");
        let late = folder.write("late", "kind: Config\n");
        let (entered, scans) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let hook = Arc::new(move || {
            let index = counter.fetch_add(1, Ordering::SeqCst) + 1;
            entered.send(index).expect("scan observer");
            if index == 1 || index == 3 {
                gate.lock()
                    .expect("gate")
                    .recv_timeout(TIME_LIMIT)
                    .expect("release scan");
            }
        });
        let (watcher, receiver) = controlled_watch(
            Plan::new(
                &resolve(&folder_sources(folder.path())),
                &ScanOptions::default(),
            ),
            hook,
        );
        hint(&watcher.input, &config);
        assert_eq!(scans.recv_timeout(TIME_LIMIT), Ok(1));
        std::fs::write(&config, "kind: Config\nusers: []\n").expect("outside edit");
        let callback = Arc::clone(&watcher.input);
        let base = folder.path().to_path_buf();
        let (sent, finished) = mpsc::channel();
        let producer = std::thread::spawn(move || {
            for i in 0..10_000 {
                hint(&callback, &base.join(format!("hint-{i}")));
            }
            callback.hint(Ok(Event::new(EventKind::Any)));
            sent.send(()).expect("callback completes");
        });
        assert_eq!(
            finished.recv_timeout(TIME_LIMIT),
            Ok(()),
            "callback must not wait for scan or reader"
        );
        producer.join().expect("producer");
        let observed = watcher.statistics().snapshot();
        assert_eq!(observed.ingress.max_pending_records, 256);
        assert!(observed.ingress.overflow_collapses > 0);
        assert!(observed.ingress.rescan_pending);
        release.send(()).expect("first scan");
        assert_eq!(scans.recv_timeout(TIME_LIMIT), Ok(2));
        assert_eq!(scans.recv_timeout(TIME_LIMIT), Ok(3));
        std::fs::write(&late, "kind: Config\nclusters: []\n").expect("late edit");
        hint(&watcher.input, &late);
        release.send(()).expect("followup scan");
        assert_eq!(receiver.recv_timeout(TIME_LIMIT), Ok(Change::Rescan));
        assert_eq!(receiver.recv_timeout(TIME_LIMIT), Ok(Change::Changed(late)));
        assert_eq!(scans.recv_timeout(TIME_LIMIT), Ok(4));
        assert!(
            scans.recv_timeout(DEBOUNCE * 2).is_err(),
            "one pending rescan, no replay of 10,000 hints"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        drop(watcher);
    }

    #[test]
    fn stop_during_delayed_io_discards_pending_burst_before_another_scan() {
        let folder = TempFolder::new();
        folder.write("config", "kind: Config\n");
        let (entered, scanning) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let hook = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            entered.send(()).expect("scan entered");
            gate.lock()
                .expect("gate")
                .recv_timeout(TIME_LIMIT)
                .expect("release IO");
        });
        let (watcher, receiver) = controlled_watch(
            Plan::new(
                &resolve(&folder_sources(folder.path())),
                &ScanOptions::default(),
            ),
            hook,
        );
        hint(&watcher.input, folder.path());
        scanning.recv_timeout(TIME_LIMIT).expect("active scan");
        for i in 0..10_000 {
            hint(&watcher.input, &folder.path().join(format!("hint-{i}")));
        }
        let (done, stopped) = mpsc::channel();
        let dropper = std::thread::spawn(move || {
            drop(watcher);
            done.send(()).expect("drop done");
        });
        assert_eq!(
            receiver.recv_timeout(TIME_LIMIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        assert!(
            stopped.try_recv().is_err(),
            "current IO must finish before join"
        );
        release.send(()).expect("release current IO");
        stopped.recv_timeout(TIME_LIMIT).expect("stop after IO");
        dropper.join().expect("dropper");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "queued windows and extra sync rounds are skipped"
        );
    }

    #[test]
    fn retained_paths_do_not_replace_environment_or_default_folder_sources() {
        for use_env in [false, true] {
            let root = TempFolder::new();
            let config = root.write("home/.kube/config", "kind: Config\n");
            let other = root.write("home/.kube/other", "kind: Config\n");
            let env_file = root.write("env/config", "kind: Config\n");
            let retained = root.write("retained/config", "kind: Config\n");
            let sources = Sources {
                home: Some(root.path().join("home")),
                kubeconfig_env: use_env.then(|| env_file.as_os_str().to_os_string()),
                ..Sources::default()
            };
            let extras = [
                retained.clone(),
                retained.parent().expect("parent").join("./config"),
            ];
            let (_watcher, receiver) = watch_with_files(&sources, &ScanOptions::default(), &extras)
                .expect("watch retained");
            std::thread::sleep(Duration::from_millis(300));
            let mut expected = vec![Change::Changed(retained.clone())];
            let selected = if use_env {
                vec![env_file]
            } else {
                vec![config, other]
            };
            for path in selected.into_iter().chain([retained]) {
                std::fs::write(&path, "kind: Config\nusers: []\n").expect("edit");
                if !expected.contains(&Change::Changed(path.clone())) {
                    expected.push(Change::Changed(path));
                }
            }
            expect_changes(&receiver, expected);
        }
    }

    #[test]
    fn grouped_watch_covers_all_groups_and_retained_paths_with_first_alias_spelling() {
        let root = TempFolder::new();
        let home = root.write("home/.kube/config", "kind: Config\n");
        let other = root.write("home/.kube/other", "kind: Config\n");
        let settings = root.write("settings/config", "kind: Config\n");
        let env = root.write("env/config", "kind: Config\n");
        let cli = root.write("cli/config", "kind: Config\n");
        let retained = root.write("retained/config", "kind: Config\n");
        let groups = [
            Sources {
                home: Some(root.path().join("home")),
                ..Sources::default()
            },
            Sources {
                files: vec![settings.clone(), root.path().join("home/.kube/./other")],
                ..Sources::default()
            },
            Sources {
                kubeconfig_env: Some(env.clone().into_os_string()),
                ..Sources::default()
            },
            Sources {
                files: vec![cli.clone()],
                ..Sources::default()
            },
        ];
        let (watcher, receiver) = watch_groups_with_files(
            &groups,
            &ScanOptions::default(),
            std::slice::from_ref(&retained),
        )
        .expect("grouped watch");
        let paths = [home, other, settings, env, cli, retained];
        for path in &paths {
            std::fs::write(path, "kind: Config\nusers: []\n").expect("edit");
            hint(&watcher.input, path);
        }
        expect_changes(&receiver, paths.into_iter().map(Change::Changed).collect());
    }

    #[test]
    fn many_file_sync_overflows_delivery_and_later_named_changes_resume() {
        let folder = TempFolder::new();
        let (watcher, receiver) = controlled_watch(
            Plan::new(
                &resolve(&folder_sources(folder.path())),
                &ScanOptions::default(),
            ),
            Arc::new(|| {}),
        );
        for index in 0..300 {
            folder.write(&format!("config-{index:03}"), "kind: Config\n");
        }
        hint(&watcher.input, folder.path());
        assert_eq!(receiver.recv_timeout(TIME_LIMIT), Ok(Change::Rescan));
        assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty));
        let config = folder.write("config-000", "kind: Config\nusers: []\n");
        hint(&watcher.input, &config);
        assert_eq!(
            receiver.recv_timeout(TIME_LIMIT),
            Ok(Change::Changed(config))
        );
    }

    #[cfg(unix)]
    #[test]
    fn ordinary_native_named_retarget_of_equal_data_reports_logical_path() {
        let root = TempFolder::new();
        let a = root.write("targets/a", "kind: Config\nusers: []\n");
        let b = root.write("targets/b", "kind: Config\nusers: []\n");
        let time = std::fs::metadata(&a)
            .expect("metadata")
            .modified()
            .expect("mtime");
        std::fs::File::options()
            .write(true)
            .open(&b)
            .expect("target B")
            .set_times(std::fs::FileTimes::new().set_modified(time))
            .expect("equal mtime");
        assert_eq!(
            std::fs::metadata(&a).expect("A").modified().expect("mtime"),
            std::fs::metadata(&b).expect("B").modified().expect("mtime")
        );
        let folder = root.folder("sources");
        let link = folder.join("config");
        std::os::unix::fs::symlink(&a, &link).expect("link A");
        let (_watcher, receiver) = start(&file_sources(&link), &ScanOptions::default());
        let replacement = folder.join("link.tmp");
        std::os::unix::fs::symlink(&b, &replacement).expect("link B");
        std::fs::rename(replacement, &link).expect("retarget");
        expect_changes(&receiver, vec![Change::Changed(link)]);
        assert_eq!(
            std::fs::read(a).expect("A unchanged"),
            std::fs::read(b).expect("B unchanged")
        );
    }

    #[test]
    fn pathless_loss_rearms_a_dead_watch_with_unchanged_folder_identity() {
        let folder = TempFolder::new();
        let (mut backend, batches) = test_backend();
        let mut state = State::new(Plan::new(
            &resolve(&folder_sources(folder.path())),
            &ScanOptions::default(),
        ));
        state.start(&mut backend).expect("start");
        super::tests::drain(&batches);
        backend.unwatch(folder.path()).expect("dead watch");
        let lost = window(Ok(Event::new(EventKind::Any)));
        assert_eq!(state.handle(lost, &mut backend), vec![Change::Rescan]);
        let config = folder.write("config", "kind: Config\n");
        let window = batches
            .take(Some(TIME_LIMIT))
            .expect("registration restored");
        assert_eq!(
            state.handle(window, &mut backend),
            vec![Change::Added(config)]
        );
    }

    #[test]
    fn own_file_and_directory_reads_do_not_schedule_more_syncs() {
        let folder = TempFolder::new();
        let config = folder.write("config", "kind: Config\n");
        let (mut backend, batches) = test_backend();
        let mut state = State::new(Plan::new(
            &resolve(&folder_sources(folder.path())),
            &ScanOptions::default(),
        ));
        state.start(&mut backend).expect("start");
        super::tests::drain(&batches);
        for _ in 0..10 {
            assert_eq!(
                std::fs::read_to_string(&config).expect("read"),
                "kind: Config\n"
            );
            assert_eq!(state.snapshot().len(), 1);
        }
        assert!(
            batches.take(Some(DEBOUNCE * 2)).is_none(),
            "own reads must not feed refresh loops"
        );
        let changed = folder.write("config", "kind: Config\nusers: []\n");
        let window = batches.take(Some(TIME_LIMIT)).expect("writes still arrive");
        assert_eq!(
            state.handle(window, &mut backend),
            vec![Change::Changed(changed)]
        );
    }
}
