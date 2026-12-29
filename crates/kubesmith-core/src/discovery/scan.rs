//! The walk of a folder: which entries are candidate files.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use super::detect::ReadProblem;
use super::patterns::NamePatterns;

/// Folders that a scan does not enter. `kubectl` keeps its caches there.
pub const SKIPPED_FOLDERS: [&str; 2] = ["cache", "http-cache"];

/// One result of a folder walk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ScanEntry {
    /// A regular file, or a symlink to a regular file inside the folder.
    File(PathBuf),
    /// An entry that the walk cannot read.
    Unreadable(PathBuf, ReadProblem),
}

/// Walk the folder `root` down to `max_depth` and return the candidate files
/// in path order.
///
/// Depth 1 is the files in `root`. The walk does not enter the folders in
/// [`SKIPPED_FOLDERS`] below `root` and does not follow symlinks, so loops
/// cannot happen. An entry below `root` whose name matches `ignore` is not
/// listed, and a matching folder is not entered. A symlink is listed only when it points to a regular file
/// whose canonical path is inside the canonical path of `root`. Other
/// entries, such as folders, sockets and pipes, are not listed.
///
/// # Errors
///
/// Returns a [`ReadProblem`] when `root` is missing, cannot be read or is
/// not a folder.
pub(crate) fn scan_folder(
    root: &Path,
    max_depth: usize,
    ignore: &NamePatterns,
) -> Result<Vec<ScanEntry>, ReadProblem> {
    let canonical_root = fs::canonicalize(root).map_err(|error| ReadProblem::from(error.kind()))?;
    if !canonical_root.is_dir() {
        return Err(ReadProblem::NotAFile);
    }
    if max_depth == 0 {
        return Ok(Vec::new());
    }
    let walk = WalkDir::new(root)
        .min_depth(1)
        .max_depth(max_depth)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name();
            !(ignore.matches_name(name) || (entry.file_type().is_dir() && is_skipped(name)))
        });
    let mut entries = Vec::new();
    for item in walk {
        match item {
            Ok(entry) => {
                let file_type = entry.file_type();
                let listed = file_type.is_file()
                    || (file_type.is_symlink()
                        && links_to_file_inside(entry.path(), &canonical_root));
                if listed {
                    entries.push(ScanEntry::File(entry.into_path()));
                }
            }
            Err(error) => {
                if let Some(path) = error.path() {
                    // An error without an IO error is a symlink loop. The walk
                    // does not follow symlinks, so it cannot occur.
                    let problem = error.io_error().map_or(ReadProblem::NotAFile, |io_error| {
                        ReadProblem::from(io_error.kind())
                    });
                    entries.push(ScanEntry::Unreadable(path.to_path_buf(), problem));
                }
            }
        }
    }
    Ok(entries)
}

/// Return true when `name` is one of [`SKIPPED_FOLDERS`].
pub(crate) fn is_skipped(name: &OsStr) -> bool {
    SKIPPED_FOLDERS.iter().any(|skipped| name == *skipped)
}

/// Return true when the symlink `link` resolves to a regular file inside
/// `canonical_root`. A broken link gives false.
fn links_to_file_inside(link: &Path, canonical_root: &Path) -> bool {
    fs::canonicalize(link)
        .is_ok_and(|target| target.starts_with(canonical_root) && target.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::test_support::TempFolder;

    /// Scan `root` down to `max_depth` without ignore patterns.
    fn scan(root: &Path, max_depth: usize) -> Result<Vec<ScanEntry>, ReadProblem> {
        scan_folder(root, max_depth, &NamePatterns::default())
    }

    fn files(entries: &[ScanEntry]) -> Vec<PathBuf> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                ScanEntry::File(path) => Some(path.clone()),
                ScanEntry::Unreadable(..) => None,
            })
            .collect()
    }

    #[test]
    fn depth_one_lists_only_the_files_of_the_folder_in_name_order() {
        let folder = TempFolder::new();
        let b = folder.write("b", "");
        let a = folder.write("a", "");
        folder.write("sub/c", "");
        let entries = scan(folder.path(), 1).expect("folder scans");
        assert_eq!(files(&entries), vec![a, b]);
    }

    #[test]
    fn larger_depth_enters_subfolders_and_stops_at_the_depth() {
        let folder = TempFolder::new();
        let top = folder.write("top", "");
        let one = folder.write("sub/one", "");
        let two = folder.write("sub/deeper/two", "");
        folder.write("sub/deeper/deepest/three", "");
        let entries = scan(folder.path(), 3).expect("folder scans");
        assert_eq!(files(&entries), vec![two, one, top]);
    }

    #[test]
    fn zero_depth_lists_nothing() {
        let folder = TempFolder::new();
        folder.write("config", "");
        assert_eq!(scan(folder.path(), 0), Ok(Vec::new()));
    }

    #[test]
    fn cache_folders_below_the_root_are_skipped() {
        let folder = TempFolder::new();
        let config = folder.write("config", "");
        folder.write("cache/discovery/x", "");
        folder.write("http-cache/y", "");
        folder.write("sub/cache/z", "");
        let kept = folder.write("sub/cache-old", "");
        let entries = scan(folder.path(), 5).expect("folder scans");
        assert_eq!(files(&entries), vec![config, kept]);
    }

    #[test]
    fn files_named_like_skipped_folders_are_listed() {
        let folder = TempFolder::new();
        let cache = folder.write("cache", "");
        let http_cache = folder.write("sub/http-cache", "");
        let entries = scan(folder.path(), 2).expect("folder scans");
        assert_eq!(files(&entries), vec![cache, http_cache]);
    }

    #[test]
    fn root_named_cache_is_scanned() {
        let folder = TempFolder::new();
        let root = folder.folder("cache");
        let inside = folder.write("cache/config", "");
        let entries = scan(&root, 1).expect("folder scans");
        assert_eq!(files(&entries), vec![inside]);
    }

    #[test]
    fn missing_root_is_not_found() {
        let folder = TempFolder::new();
        assert_eq!(
            scan(&folder.path().join("missing"), 1),
            Err(ReadProblem::NotFound)
        );
    }

    #[test]
    fn file_as_root_is_not_a_folder() {
        let folder = TempFolder::new();
        let file = folder.write("config", "");
        assert_eq!(scan(&file, 1), Err(ReadProblem::NotAFile));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_a_file_outside_the_folder_is_not_listed() {
        let outside = TempFolder::new();
        let target = outside.write("secret-config", "kind: Config\n");
        let folder = TempFolder::new();
        let config = folder.write("config", "");
        std::os::unix::fs::symlink(&target, folder.path().join("link")).expect("symlink");
        let entries = scan(folder.path(), 1).expect("folder scans");
        assert_eq!(files(&entries), vec![config]);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_a_file_inside_the_folder_is_listed_by_its_link_path() {
        let folder = TempFolder::new();
        let config = folder.write("sub/config", "");
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(&config, &link).expect("symlink");
        let entries = scan(folder.path(), 1).expect("folder scans");
        assert_eq!(files(&entries), vec![link]);
    }

    #[cfg(unix)]
    #[test]
    fn relative_symlink_that_escapes_with_dot_dot_is_not_listed() {
        let parent = TempFolder::new();
        parent.write("outside", "kind: Config\n");
        let root = parent.folder("root");
        std::os::unix::fs::symlink("../outside", root.join("link")).expect("symlink");
        let entries = scan(&root, 1).expect("folder scans");
        assert!(files(&entries).is_empty(), "{entries:?}");
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loop_and_folder_links_are_not_followed() {
        let folder = TempFolder::new();
        let config = folder.write("sub/config", "");
        std::os::unix::fs::symlink(folder.path(), folder.path().join("sub/loop")).expect("symlink");
        std::os::unix::fs::symlink("broken-target", folder.path().join("broken")).expect("symlink");
        let entries = scan(folder.path(), 10).expect("folder scans");
        assert_eq!(files(&entries), vec![config]);
    }

    #[cfg(unix)]
    #[test]
    fn root_given_through_a_symlink_keeps_inside_links() {
        let real = TempFolder::new();
        let config = real.write("sub/config", "");
        std::os::unix::fs::symlink(&config, real.path().join("link")).expect("symlink");
        let holder = TempFolder::new();
        let root_link = holder.path().join("kube");
        std::os::unix::fs::symlink(real.path(), &root_link).expect("symlink");
        let entries = scan(&root_link, 1).expect("folder scans");
        assert_eq!(files(&entries), vec![root_link.join("link")]);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_subfolder_is_reported() {
        use std::os::unix::fs::PermissionsExt;

        let folder = TempFolder::new();
        let locked = folder.folder("locked");
        folder.write("locked/config", "");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock");
        // The root user can read every folder. Then the test has nothing to check.
        let can_read = fs::read_dir(&locked).is_ok();
        let entries = scan(folder.path(), 2);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).expect("unlock");
        if !can_read {
            assert_eq!(
                entries,
                Ok(vec![ScanEntry::Unreadable(
                    locked,
                    ReadProblem::PermissionDenied
                )])
            );
        }
    }

    #[test]
    fn ignored_file_is_not_listed() {
        let folder = TempFolder::new();
        let config = folder.write("config", "");
        folder.write("config.old", "");
        let ignore = NamePatterns::new(&["*.old"]).expect("valid pattern");
        let entries = scan_folder(folder.path(), 1, &ignore).expect("folder scans");
        assert_eq!(files(&entries), vec![config]);
    }

    #[test]
    fn ignored_folder_is_not_entered() {
        let folder = TempFolder::new();
        folder.write("archive/dev.yaml", "");
        folder.write("team/archive/prod.yaml", "");
        let kept = folder.write("team/config", "");
        let ignore = NamePatterns::new(&["archive"]).expect("valid pattern");
        let entries = scan_folder(folder.path(), 3, &ignore).expect("folder scans");
        assert_eq!(files(&entries), vec![kept]);
    }

    #[test]
    fn ignore_patterns_match_names_and_not_the_root() {
        let parent = TempFolder::new();
        let root = parent.folder("old-root");
        let config = parent.write("old-root/config", "");
        parent.write("old-root/old-2025/config", "");
        let ignore = NamePatterns::new(&["old-*"]).expect("valid pattern");
        let entries = scan_folder(&root, 2, &ignore).expect("folder scans");
        assert_eq!(files(&entries), vec![config]);
    }

    #[test]
    fn skipped_names_are_exact() {
        assert!(is_skipped(OsStr::new("cache")));
        assert!(is_skipped(OsStr::new("http-cache")));
        assert!(!is_skipped(OsStr::new("Cache")));
        assert!(!is_skipped(OsStr::new("cache2")));
    }
}
