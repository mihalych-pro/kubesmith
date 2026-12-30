//! Discovery of kubeconfig files: sources, folder scan, detection, backup
//! marks and watching.
//!
//! The caller passes the value of `KUBECONFIG` and the home folder, so the
//! module reads no environment.
//!
//! ```no_run
//! use kubesmith_core::discovery::{discover, ScanOptions, Sources};
//!
//! let sources = Sources {
//!     kubeconfig_env: std::env::var_os("KUBECONFIG"),
//!     home: std::env::home_dir(),
//!     ..Sources::default()
//! };
//! for found in discover(&sources, &ScanOptions::default()) {
//!     println!("{} {:?}", found.path.display(), found.class);
//! }
//! ```

mod detect;
mod patterns;
mod scan;
mod sources;
#[cfg(not(target_arch = "wasm32"))]
mod watch;

#[cfg(test)]
mod test_support;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub use detect::{BINARY_PROBE_LEN, Class, NotKubeconfigReason, ReadProblem, classify_bytes};
pub use patterns::{DEFAULT_BACKUP_PATTERNS, NamePatterns, PatternError};
pub use scan::SKIPPED_FOLDERS;
pub use sources::{Origin, Sources, path_key as source_key, split_kubeconfig};

/// The kind of a watch failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchErrorKind {
    /// The system limit of watches is reached.
    TooManyWatches,
    /// An IO error.
    Io(std::io::ErrorKind),
    /// Another error of the watch backend.
    Other,
}

#[cfg(not(target_arch = "wasm32"))]
pub use watch::{
    Change, DEBOUNCE, QueueStatistics, WatchError, WatchEvents, WatchStatistics,
    WatchStatisticsSnapshot, Watcher, watch, watch_groups_with_files, watch_with_files,
};

use detect::{classify_file, scan_skips};
use scan::{ScanEntry, scan_folder};
use sources::{Target, path_key, resolve};

/// The default size limit of a file: 5 MiB.
pub const DEFAULT_SIZE_LIMIT: u64 = 5 * 1024 * 1024;

/// The default depth of a folder scan: the files in the folder.
pub const DEFAULT_MAX_DEPTH: usize = 1;

/// Options of a scan.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// The deepest level of a folder scan. Depth 1 is the files in the
    /// folder, depth 2 adds the files in its subfolders. Depth 0 lists
    /// nothing.
    pub max_depth: usize,
    /// Files larger than this number of bytes are not read.
    pub size_limit: u64,
    /// The patterns that mark a file as a backup.
    pub backup_patterns: NamePatterns,
    /// The patterns of the files and folders that a folder scan skips. A
    /// scan does not list a matching file and does not enter a matching
    /// folder. Explicit files are never skipped.
    pub ignore_patterns: NamePatterns,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_DEPTH,
            size_limit: DEFAULT_SIZE_LIMIT,
            backup_patterns: NamePatterns::default_backup(),
            ignore_patterns: NamePatterns::default(),
        }
    }
}

/// One listed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The path of the file, as the source gives it. A file found in a
    /// folder has the folder path as its prefix.
    pub path: PathBuf,
    /// Where the file comes from.
    pub origin: Origin,
    /// What the file holds.
    pub class: Class,
    /// True when the file name matches a backup pattern.
    pub is_backup: bool,
}

/// Find the files of `sources` and return them in source order.
///
/// A file of [`Sources::files`], of `KUBECONFIG` or the default
/// `~/.kube/config` is always listed, whatever its class, also when it is
/// missing. A folder scan lists regular files and inside symlinks, and skips
/// files over the size limit, binary files and the entries that match an
/// ignore pattern. A folder of
/// [`Sources::folders`] that cannot be read is listed with class
/// [`Class::Unreadable`]; a missing default folder `~/.kube` is not listed.
/// A file is listed once, with the spelling and the origin of its first
/// source. Two spellings are one file when their parent folders have the
/// same canonical path, for example `config` and `./config`.
pub fn discover(sources: &Sources, options: &ScanOptions) -> Vec<Found> {
    discover_groups(std::slice::from_ref(sources), options)
}

/// Discover ordered source groups with one shared alias check.
/// Each group keeps its normal resolution and missing-source rules.
pub fn discover_groups(groups: &[Sources], options: &ScanOptions) -> Vec<Found> {
    let mut listed = Listed::new(options);
    for target in groups.iter().flat_map(resolve) {
        match target {
            Target::File { path, origin } => {
                let class = classify_file(&path, options.size_limit);
                listed.push(path, origin, class);
            }
            Target::Folder { path, origin } => {
                match scan_folder(&path, options.max_depth, &options.ignore_patterns) {
                    Ok(entries) => listed.push_scan(entries, origin),
                    Err(problem) if origin == Origin::Folder => {
                        listed.push(path, origin, Class::Unreadable(problem));
                    }
                    Err(_) => {}
                }
            }
        }
    }
    listed.found
}

/// The files listed so far and the keys of their paths.
struct Listed<'a> {
    options: &'a ScanOptions,
    seen: HashSet<PathBuf>,
    found: Vec<Found>,
}

impl<'a> Listed<'a> {
    fn new(options: &'a ScanOptions) -> Self {
        Self {
            options,
            seen: HashSet::new(),
            found: Vec::new(),
        }
    }

    /// Return true when a file with the key of `path` is listed already.
    fn is_listed(&self, path: &Path) -> bool {
        self.seen.contains(&path_key(path))
    }

    /// Add the file at `path` when no file with the same key is listed yet.
    /// The first spelling of a path stays.
    fn push(&mut self, path: PathBuf, origin: Origin, class: Class) {
        if !self.seen.insert(path_key(&path)) {
            return;
        }
        let is_backup = self.options.backup_patterns.matches(&path);
        self.found.push(Found {
            path,
            origin,
            class,
            is_backup,
        });
    }

    /// Add the files of a folder scan. Files over the size limit and binary
    /// files are not added.
    fn push_scan(&mut self, entries: Vec<ScanEntry>, origin: Origin) {
        for entry in entries {
            match entry {
                ScanEntry::File(path) => {
                    if self.is_listed(&path) || scan_skips(&path, self.options.size_limit) {
                        continue;
                    }
                    let class = classify_file(&path, self.options.size_limit);
                    self.push(path, origin, class);
                }
                ScanEntry::Unreadable(path, problem) => {
                    self.push(path, origin, Class::Unreadable(problem));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml::YamlError;
    use test_support::TempFolder;

    const KUBECONFIG: &str = "apiVersion: v1\nkind: Config\nclusters: []\n";
    const NO_KIND: &str = include_str!("../../tests/fixtures/yaml/no-kind.yaml");

    fn summary(found: &[Found]) -> Vec<(PathBuf, Origin, Class, bool)> {
        found
            .iter()
            .map(|item| {
                (
                    item.path.clone(),
                    item.origin,
                    item.class.clone(),
                    item.is_backup,
                )
            })
            .collect()
    }

    fn joined(items: &[&std::path::Path]) -> std::ffi::OsString {
        std::env::join_paths(items).expect("test paths have no separator")
    }

    #[test]
    fn kubeconfig_list_gives_client_go_order_and_lists_missing_files() {
        let folder = TempFolder::new();
        let a = folder.write("a", KUBECONFIG);
        let b = folder.write("b", NO_KIND);
        let missing = folder.path().join("missing");
        let empty = std::path::Path::new("");
        let sources = Sources {
            kubeconfig_env: Some(joined(&[&b, empty, &missing, &a, &b, empty])),
            home: Some(folder.path().join("home")),
            ..Sources::default()
        };
        let found = discover(&sources, &ScanOptions::default());
        assert_eq!(
            summary(&found),
            vec![
                (b, Origin::KubeconfigEnv, Class::Kubeconfig, false),
                (
                    missing,
                    Origin::KubeconfigEnv,
                    Class::Unreadable(ReadProblem::NotFound),
                    false
                ),
                (a, Origin::KubeconfigEnv, Class::Kubeconfig, false),
            ]
        );
    }

    #[test]
    fn no_sources_list_default_file_then_the_files_of_dot_kube() {
        let home = TempFolder::new();
        let config = home.write(".kube/config", KUBECONFIG);
        let backup = home.write(".kube/config.bak-20261112", KUBECONFIG);
        let other = home.write(".kube/notes.yaml", "title: notes\n");
        home.write(".kube/cache/discovery/servers.json", "{}");
        home.write(".kube/http-cache/entry", "{}");
        let sources = Sources {
            home: Some(home.path().to_path_buf()),
            ..Sources::default()
        };
        let found = discover(&sources, &ScanOptions::default());
        assert_eq!(
            summary(&found),
            vec![
                (config, Origin::DefaultFile, Class::Kubeconfig, false),
                (backup, Origin::DefaultFolder, Class::Kubeconfig, true),
                (
                    other,
                    Origin::DefaultFolder,
                    Class::NotKubeconfig(NotKubeconfigReason::NoKubeconfigKeys),
                    false
                ),
            ]
        );
    }

    #[test]
    fn missing_default_folder_lists_only_the_missing_default_file() {
        let home = TempFolder::new();
        let sources = Sources {
            home: Some(home.path().to_path_buf()),
            ..Sources::default()
        };
        let found = discover(&sources, &ScanOptions::default());
        assert_eq!(
            summary(&found),
            vec![(
                home.path().join(".kube/config"),
                Origin::DefaultFile,
                Class::Unreadable(ReadProblem::NotFound),
                false
            )]
        );
    }

    #[test]
    fn scan_of_fixture_folder_lists_right_classes_and_skips_the_rest() {
        let folder = TempFolder::new();
        let broken = folder.write("broken.yaml", "clusters:\n- name: \"open\n");
        let config = folder.write("config", NO_KIND);
        let orig = folder.write("config.orig", KUBECONFIG);
        let tilde = folder.write("config~", KUBECONFIG);
        let empty = folder.write("empty", "");
        let list = folder.write("list.yaml", "- one\n- two\n");
        folder.write("binary", b"kind: Config\n\0\x01\x02");
        folder.write("large", "#".repeat(1024));
        folder.write("cache/config", KUBECONFIG);
        folder.write("deep/config", KUBECONFIG);
        let options = ScanOptions {
            size_limit: 512,
            ..ScanOptions::default()
        };
        let sources = Sources {
            folders: vec![folder.path().to_path_buf()],
            ..Sources::default()
        };
        let found = discover(&sources, &options);
        let classes: Vec<_> = summary(&found);
        assert_eq!(
            classes,
            vec![
                (
                    broken,
                    Origin::Folder,
                    Class::YamlError(YamlError::Syntax {
                        line: 2,
                        column: 9,
                        problem: crate::yaml::SyntaxProblem::UnterminatedString,
                    }),
                    false
                ),
                (config, Origin::Folder, Class::Kubeconfig, false),
                (orig, Origin::Folder, Class::Kubeconfig, true),
                (tilde, Origin::Folder, Class::Kubeconfig, true),
                (empty, Origin::Folder, Class::Empty, false),
                (
                    list,
                    Origin::Folder,
                    Class::NotKubeconfig(NotKubeconfigReason::NotAMapping),
                    false
                ),
            ]
        );
    }

    #[test]
    fn deeper_scan_reaches_subfolders_but_not_caches() {
        let folder = TempFolder::new();
        let config = folder.write("config", KUBECONFIG);
        let deep = folder.write("team/prod/config", KUBECONFIG);
        folder.write("team/prod/cache/config", KUBECONFIG);
        folder.write("team/prod/too/deep/config", KUBECONFIG);
        let options = ScanOptions {
            max_depth: 3,
            ..ScanOptions::default()
        };
        let sources = Sources {
            folders: vec![folder.path().to_path_buf()],
            ..Sources::default()
        };
        let paths: Vec<_> = discover(&sources, &options)
            .into_iter()
            .map(|item| item.path)
            .collect();
        assert_eq!(paths, vec![config, deep]);
    }

    #[test]
    fn explicit_file_is_listed_whatever_its_class() {
        let folder = TempFolder::new();
        let binary = folder.write("binary", b"\0\0\0");
        let large = folder.write("large", "#".repeat(200));
        let other = folder.write("other.yaml", "kind: Pod\n");
        let options = ScanOptions {
            size_limit: 100,
            ..ScanOptions::default()
        };
        let sources = Sources {
            files: vec![binary.clone(), large.clone(), other.clone()],
            ..Sources::default()
        };
        assert_eq!(
            summary(&discover(&sources, &options)),
            vec![
                (
                    binary,
                    Origin::File,
                    Class::NotKubeconfig(NotKubeconfigReason::Binary),
                    false
                ),
                (large, Origin::File, Class::TooLarge, false),
                (
                    other,
                    Origin::File,
                    Class::NotKubeconfig(NotKubeconfigReason::NoKubeconfigKeys),
                    false
                ),
            ]
        );
    }

    #[test]
    fn two_spellings_of_one_file_are_listed_once_with_the_first_spelling() {
        let folder = TempFolder::new();
        let config = folder.write("config", KUBECONFIG);
        folder.write("other", KUBECONFIG);
        folder.folder("sub");
        let sources = Sources {
            files: vec![config.clone()],
            folders: vec![folder.path().join("sub/..")],
            ..Sources::default()
        };
        let found = discover(&sources, &ScanOptions::default());
        assert_eq!(
            summary(&found),
            vec![
                (config, Origin::File, Class::Kubeconfig, false),
                (
                    folder.path().join("sub/../other"),
                    Origin::Folder,
                    Class::Kubeconfig,
                    false
                ),
            ]
        );
    }

    #[test]
    fn missing_explicit_folder_is_listed_as_unreadable() {
        let folder = TempFolder::new();
        let missing = folder.path().join("missing");
        let sources = Sources {
            folders: vec![missing.clone()],
            ..Sources::default()
        };
        assert_eq!(
            summary(&discover(&sources, &ScanOptions::default())),
            vec![(
                missing,
                Origin::Folder,
                Class::Unreadable(ReadProblem::NotFound),
                false
            )]
        );
    }

    #[test]
    fn caller_backup_patterns_change_the_marks() {
        let folder = TempFolder::new();
        let config = folder.write("config", KUBECONFIG);
        let old = folder.write("config-old", KUBECONFIG);
        let options = ScanOptions {
            backup_patterns: NamePatterns::new(&["*-old"]).expect("valid pattern"),
            ..ScanOptions::default()
        };
        let sources = Sources {
            files: vec![config.clone(), old.clone()],
            ..Sources::default()
        };
        let marks: Vec<_> = discover(&sources, &options)
            .into_iter()
            .map(|item| (item.path, item.is_backup))
            .collect();
        assert_eq!(marks, vec![(config, false), (old, true)]);
    }

    fn ignore_old() -> ScanOptions {
        ScanOptions {
            max_depth: 3,
            ignore_patterns: NamePatterns::new(&["*.old", "archive"]).expect("valid patterns"),
            ..ScanOptions::default()
        }
    }

    #[test]
    fn ignore_patterns_skip_scanned_entries_but_not_explicit_files() {
        let folder = TempFolder::new();
        let explicit = folder.write("files/team.old", KUBECONFIG);
        let config = folder.write("scan/config", KUBECONFIG);
        folder.write("scan/config.old", KUBECONFIG);
        folder.write("scan/archive/dev.yaml", KUBECONFIG);
        let sources = Sources {
            files: vec![explicit.clone()],
            folders: vec![folder.path().join("scan")],
            ..Sources::default()
        };
        let paths: Vec<_> = discover(&sources, &ignore_old())
            .into_iter()
            .map(|item| (item.path, item.origin))
            .collect();
        assert_eq!(
            paths,
            vec![(explicit, Origin::File), (config, Origin::Folder)]
        );
    }

    #[test]
    fn ignore_patterns_keep_kubeconfig_entries() {
        let folder = TempFolder::new();
        let old = folder.write("dev.old", KUBECONFIG);
        let sources = Sources {
            kubeconfig_env: Some(joined(&[&old])),
            ..Sources::default()
        };
        let paths: Vec<_> = discover(&sources, &ignore_old())
            .into_iter()
            .map(|item| item.path)
            .collect();
        assert_eq!(paths, vec![old]);
    }

    #[test]
    fn ignore_patterns_keep_the_default_file_and_skip_in_dot_kube() {
        let home = TempFolder::new();
        let config = home.write(".kube/config", KUBECONFIG);
        home.write(".kube/dev.old", KUBECONFIG);
        let options = ScanOptions {
            ignore_patterns: NamePatterns::new(&["config", "*.old"]).expect("valid patterns"),
            ..ScanOptions::default()
        };
        let sources = Sources {
            home: Some(home.path().to_path_buf()),
            ..Sources::default()
        };
        let paths: Vec<_> = discover(&sources, &options)
            .into_iter()
            .map(|item| (item.path, item.origin))
            .collect();
        assert_eq!(paths, vec![(config, Origin::DefaultFile)]);
    }

    #[test]
    fn default_options_refuse_a_file_over_five_mebibytes() {
        let folder = TempFolder::new();
        let at_limit = folder.write("at-limit", [b' '; BINARY_PROBE_LEN]);
        // The text prefix passes the binary probe. The rest of the file is sparse.
        std::fs::File::options()
            .write(true)
            .open(&at_limit)
            .unwrap()
            .set_len(5 * 1024 * 1024)
            .unwrap();
        let small = folder.write("config", KUBECONFIG);
        let large = folder.write("large", "");
        // A sparse file: the length is over the limit, but the disk holds no data.
        std::fs::File::options()
            .write(true)
            .open(&large)
            .unwrap()
            .set_len(5 * 1024 * 1024 + 1)
            .unwrap();
        let sources = Sources {
            files: vec![small.clone(), large.clone()],
            ..Sources::default()
        };
        assert_eq!(
            summary(&discover(&sources, &ScanOptions::default())),
            vec![
                (small.clone(), Origin::File, Class::Kubeconfig, false),
                (large, Origin::File, Class::TooLarge, false),
            ]
        );
        let scan = Sources {
            folders: vec![folder.path().to_path_buf()],
            ..Sources::default()
        };
        let paths: Vec<_> = discover(&scan, &ScanOptions::default())
            .into_iter()
            .map(|item| item.path)
            .collect();
        assert_eq!(paths, vec![at_limit, small]);
    }
}
