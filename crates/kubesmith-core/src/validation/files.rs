//! The checks of files that the configuration names. They run only when the caller turns them
//! on, and they read no file content.
//!
//! The named files are those of client-go `tools/clientcmd/loader.go` lines 606-617. A relative
//! path is joined to the base folder, as `ResolvePaths` (lines 620-630) joins it to the folder of
//! the kubeconfig. `~` is not expanded.

use std::fs::File;
use std::path::{MAIN_SEPARATOR, Path};

use super::{Code, Diagnostic, FileChecks};
use crate::yaml::YamlPath;

/// How a named file is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Check {
    /// The file can be read (client-go `validation.go` lines 251-258, 290-305). See
    /// [`is_readable_file`].
    Opens,
    /// An exec command with a path separator exists. A command without a separator is looked up
    /// in `PATH` when the plugin runs, so it is not checked.
    CommandExists,
}

/// Return `file-unreadable` for the field `key` below `at` when its file fails `check`.
///
/// The function gives nothing when file checks are off or `value` is empty.
pub(super) fn unreadable(
    files: &FileChecks,
    at: &YamlPath,
    key: &str,
    value: Option<&str>,
    check: Check,
) -> Option<Diagnostic> {
    let FileChecks::RelativeTo(folder) = files else {
        return None;
    };
    let value = value.filter(|value| !value.is_empty())?;
    if check == Check::CommandExists && !value.contains(MAIN_SEPARATOR) {
        return None;
    }
    let path = folder.join(value);
    let usable = match check {
        Check::Opens => is_readable_file(&path),
        Check::CommandExists => path.exists(),
    };
    (!usable).then(|| Diagnostic::new(Code::FileUnreadable, at.clone().key(key)).arg("field", key))
}

/// Return true when `path` names a file that kubectl can read.
///
/// The function reads the metadata first. It opens only a regular file. An open of a named
/// pipe can block, and a read can take data that the real reader needs, so a named pipe, a
/// socket or a device is not opened and counts as readable. A directory or a missing path is
/// not readable.
fn is_readable_file(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => File::open(path).is_ok(),
        Ok(metadata) => !metadata.is_dir(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn check(files: &FileChecks, value: &str, check: Check) -> Option<Diagnostic> {
        unreadable(files, &YamlPath::root(), "client-key", Some(value), check)
    }

    #[test]
    fn with_checks_off_no_file_is_opened() {
        assert_eq!(
            check(&FileChecks::Off, "/no/such/file.key", Check::Opens),
            None
        );
    }

    #[test]
    fn a_missing_relative_file_is_reported_against_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let files = FileChecks::RelativeTo(folder.path().to_path_buf());
        let diagnostic = check(&files, "keys/dev.key", Check::Opens).unwrap();
        assert_eq!(diagnostic.code, Code::FileUnreadable);
        assert_eq!(diagnostic.path, YamlPath::root().key("client-key"));
        assert_eq!(diagnostic.arg_value("field"), Some("client-key"));
        std::fs::create_dir(folder.path().join("keys")).unwrap();
        std::fs::write(folder.path().join("keys/dev.key"), "fictional").unwrap();
        assert_eq!(check(&files, "keys/dev.key", Check::Opens), None);
    }

    #[test]
    fn an_absolute_path_ignores_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("ca.crt");
        std::fs::write(&file, "fictional").unwrap();
        let files = FileChecks::RelativeTo(PathBuf::from("/no/such/folder"));
        assert_eq!(check(&files, file.to_str().unwrap(), Check::Opens), None);
    }

    #[test]
    fn a_tilde_stays_literal() {
        let folder = tempfile::tempdir().unwrap();
        let files = FileChecks::RelativeTo(folder.path().to_path_buf());
        assert!(check(&files, "~/.kube/fictional.crt", Check::Opens).is_some());
    }

    #[test]
    fn a_directory_is_not_readable() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("keys")).unwrap();
        let files = FileChecks::RelativeTo(folder.path().to_path_buf());
        assert!(check(&files, "keys", Check::Opens).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_is_not_opened_and_counts_as_readable() {
        let folder = tempfile::tempdir().unwrap();
        let pipe = folder.path().join("pipe.key");
        let status = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap();
        assert!(status.success());
        let files = FileChecks::RelativeTo(folder.path().to_path_buf());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(check(&files, "pipe.key", Check::Opens));
        });
        let result = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the check of a named pipe blocks");
        assert_eq!(result, None);
    }

    #[test]
    fn an_empty_value_gives_nothing() {
        let files = FileChecks::RelativeTo(PathBuf::from("/no/such/folder"));
        assert_eq!(check(&files, "", Check::Opens), None);
    }

    #[test]
    fn only_a_command_with_a_separator_is_checked() {
        let folder = tempfile::tempdir().unwrap();
        let files = FileChecks::RelativeTo(folder.path().to_path_buf());
        assert_eq!(check(&files, "kubectl-login", Check::CommandExists), None);
        let relative = format!("bin{MAIN_SEPARATOR}kubectl-login");
        assert!(check(&files, &relative, Check::CommandExists).is_some());
        std::fs::create_dir(folder.path().join("bin")).unwrap();
        std::fs::write(folder.path().join("bin").join("kubectl-login"), "").unwrap();
        assert_eq!(check(&files, &relative, Check::CommandExists), None);
    }
}
