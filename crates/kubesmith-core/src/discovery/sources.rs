//! Sources of kubeconfig files and the split of the `KUBECONFIG` list.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The places where kubesmith looks for kubeconfig files.
///
/// The caller passes the value of `KUBECONFIG` and the home folder, so this
/// type reads no global state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    /// Files that the user names, for example with `--file`.
    pub files: Vec<PathBuf>,
    /// Folders that the user names, for example with `--dir`.
    pub folders: Vec<PathBuf>,
    /// The value of the `KUBECONFIG` environment variable, if it is set.
    pub kubeconfig_env: Option<OsString>,
    /// The home folder of the user, if it is known.
    pub home: Option<PathBuf>,
}

/// Where a listed file comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A file in [`Sources::files`].
    File,
    /// A file found in a folder of [`Sources::folders`].
    Folder,
    /// An entry of the `KUBECONFIG` list.
    KubeconfigEnv,
    /// The default file `~/.kube/config`.
    DefaultFile,
    /// A file found in the default folder `~/.kube`.
    DefaultFolder,
}

/// One file or folder to look at, with its origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// A file that is always listed, whatever its class.
    File { path: PathBuf, origin: Origin },
    /// A folder to scan.
    Folder { path: PathBuf, origin: Origin },
}

/// Split a `KUBECONFIG` value into paths.
///
/// The value is split by the list separator of the platform (`:` on Unix,
/// `;` on Windows). Empty entries are skipped. A duplicate entry is removed,
/// and the first entry keeps its position. Entries are compared by their
/// exact text. This is the rule of client-go v0.38.0
/// (`tools/clientcmd/loader.go`, `NewDefaultClientConfigLoadingRules`,
/// `deduplicate` and the loop in `Load`).
pub fn split_kubeconfig(value: &OsStr) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    std::env::split_paths(value)
        .filter(|path| !path.as_os_str().is_empty())
        .filter(|path| seen.insert(path.as_os_str().to_owned()))
        .collect()
}

/// Return the files and folders to look at, in order.
///
/// Explicit files and folders come first and replace all other sources, as
/// `--kubeconfig` replaces `KUBECONFIG` in `kubectl`. Without them a
/// non-empty `KUBECONFIG` gives the sources. An empty `KUBECONFIG` counts as
/// not set, as in client-go. Without both, the sources are `~/.kube/config`
/// and a scan of `~/.kube`. Without a home folder there is no default.
pub(crate) fn resolve(sources: &Sources) -> Vec<Target> {
    if !sources.files.is_empty() || !sources.folders.is_empty() {
        return explicit_targets(sources);
    }
    if let Some(value) = sources.kubeconfig_env.as_deref()
        && !value.is_empty()
    {
        return split_kubeconfig(value)
            .into_iter()
            .map(|path| Target::File {
                path,
                origin: Origin::KubeconfigEnv,
            })
            .collect();
    }
    sources
        .home
        .as_deref()
        .map(default_targets)
        .unwrap_or_default()
}

/// Split the file path `path` into its parent folder and its file name. A
/// file name without a folder has the parent `.`. A path without a file
/// name, such as `/` or `..`, gives `None`.
pub(crate) fn split_file(path: &Path) -> Option<(&Path, &OsStr)> {
    let name = path.file_name()?;
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    Some((parent, name))
}

/// Return the key that identifies the file at `path` for duplicate checks.
///
/// The key is the canonical path of the parent folder joined with the file
/// name. So `config` and `./config` give the same key, but a symlink and its
/// target stay two files. When the parent folder does not exist, the key is
/// `path` itself.
pub fn path_key(path: &Path) -> PathBuf {
    split_file(path)
        .and_then(|(parent, name)| {
            std::fs::canonicalize(parent)
                .ok()
                .map(|parent| parent.join(name))
        })
        .unwrap_or_else(|| path.to_path_buf())
}

/// Return the explicit files, then the explicit folders.
fn explicit_targets(sources: &Sources) -> Vec<Target> {
    let files = sources.files.iter().map(|path| Target::File {
        path: path.clone(),
        origin: Origin::File,
    });
    let folders = sources.folders.iter().map(|path| Target::Folder {
        path: path.clone(),
        origin: Origin::Folder,
    });
    files.chain(folders).collect()
}

/// Return `~/.kube/config` and the folder `~/.kube` for the home folder `home`.
fn default_targets(home: &Path) -> Vec<Target> {
    let folder = home.join(".kube");
    vec![
        Target::File {
            path: folder.join("config"),
            origin: Origin::DefaultFile,
        },
        Target::Folder {
            path: folder,
            origin: Origin::DefaultFolder,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(items: &[&str]) -> Vec<PathBuf> {
        items.iter().map(PathBuf::from).collect()
    }

    fn joined(items: &[&str]) -> OsString {
        std::env::join_paths(items).expect("test entries have no separator")
    }

    #[test]
    fn list_with_platform_separator_keeps_first_order() {
        let value = joined(&["/k/b", "", "/k/a", "/k/b", "", "/k/c", "/k/a"]);
        assert_eq!(split_kubeconfig(&value), paths(&["/k/b", "/k/a", "/k/c"]));
    }

    #[test]
    fn list_compares_entries_by_exact_text() {
        let value = joined(&["/k/a", "/k//a", "/k/./a"]);
        assert_eq!(
            split_kubeconfig(&value),
            paths(&["/k/a", "/k//a", "/k/./a"])
        );
    }

    #[test]
    fn list_of_separators_only_is_empty() {
        assert!(split_kubeconfig(&joined(&["", "", ""])).is_empty());
    }

    #[test]
    fn kubeconfig_entries_become_files_with_their_origin() {
        let sources = Sources {
            kubeconfig_env: Some(joined(&["/k/a", "", "/k/b", "/k/a"])),
            home: Some(PathBuf::from("/home/fictional")),
            ..Sources::default()
        };
        assert_eq!(
            resolve(&sources),
            vec![
                Target::File {
                    path: PathBuf::from("/k/a"),
                    origin: Origin::KubeconfigEnv
                },
                Target::File {
                    path: PathBuf::from("/k/b"),
                    origin: Origin::KubeconfigEnv
                },
            ]
        );
    }

    #[test]
    fn kubeconfig_of_separators_only_gives_no_sources_and_no_default() {
        let sources = Sources {
            kubeconfig_env: Some(joined(&["", ""])),
            home: Some(PathBuf::from("/home/fictional")),
            ..Sources::default()
        };
        assert!(resolve(&sources).is_empty());
    }

    #[test]
    fn empty_kubeconfig_counts_as_not_set() {
        let sources = Sources {
            kubeconfig_env: Some(OsString::new()),
            home: Some(PathBuf::from("/home/fictional")),
            ..Sources::default()
        };
        assert_eq!(
            resolve(&sources),
            default_targets(Path::new("/home/fictional"))
        );
    }

    #[test]
    fn no_sources_give_default_file_then_default_folder() {
        let sources = Sources {
            home: Some(PathBuf::from("/home/fictional")),
            ..Sources::default()
        };
        assert_eq!(
            resolve(&sources),
            vec![
                Target::File {
                    path: PathBuf::from("/home/fictional/.kube/config"),
                    origin: Origin::DefaultFile
                },
                Target::Folder {
                    path: PathBuf::from("/home/fictional/.kube"),
                    origin: Origin::DefaultFolder
                },
            ]
        );
    }

    #[test]
    fn no_sources_and_no_home_give_nothing() {
        assert!(resolve(&Sources::default()).is_empty());
    }

    #[test]
    fn explicit_sources_replace_kubeconfig_and_default() {
        let sources = Sources {
            files: paths(&["/x/one", "/x/two"]),
            folders: paths(&["/x/dir"]),
            kubeconfig_env: Some(joined(&["/k/a"])),
            home: Some(PathBuf::from("/home/fictional")),
        };
        assert_eq!(
            resolve(&sources),
            vec![
                Target::File {
                    path: PathBuf::from("/x/one"),
                    origin: Origin::File
                },
                Target::File {
                    path: PathBuf::from("/x/two"),
                    origin: Origin::File
                },
                Target::Folder {
                    path: PathBuf::from("/x/dir"),
                    origin: Origin::Folder
                },
            ]
        );
    }

    #[test]
    fn file_without_folder_has_dot_as_parent() {
        assert_eq!(
            split_file(Path::new("config")),
            Some((Path::new("."), OsStr::new("config")))
        );
        assert_eq!(
            split_file(Path::new("/k/config")),
            Some((Path::new("/k"), OsStr::new("config")))
        );
        assert_eq!(split_file(Path::new("/")), None);
    }

    #[test]
    fn two_spellings_of_one_file_have_one_key() {
        let folder = crate::discovery::test_support::TempFolder::new();
        folder.write("config", "");
        let plain = folder.path().join("config");
        let dotted = folder.path().join(".").join("config");
        let through_parent = folder.path().join("sub/../config");
        folder.folder("sub");
        assert_eq!(path_key(&plain), path_key(&dotted));
        assert_eq!(path_key(&plain), path_key(&through_parent));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_and_its_target_have_two_keys() {
        let folder = crate::discovery::test_support::TempFolder::new();
        let target = folder.write("real", "");
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        assert_ne!(path_key(&target), path_key(&link));
    }

    #[test]
    fn path_in_missing_folder_is_its_own_key() {
        let path = PathBuf::from("/missing-kubesmith-folder/x/config");
        assert_eq!(path_key(&path), path);
    }

    #[test]
    fn explicit_folder_alone_replaces_kubeconfig() {
        let sources = Sources {
            folders: paths(&["/x/dir"]),
            kubeconfig_env: Some(joined(&["/k/a"])),
            ..Sources::default()
        };
        assert_eq!(
            resolve(&sources),
            vec![Target::Folder {
                path: PathBuf::from("/x/dir"),
                origin: Origin::Folder
            }]
        );
    }
}
