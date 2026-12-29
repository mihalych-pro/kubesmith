//! Classification of one file: kubeconfig, empty, other content or a problem.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::yaml::{NodeKind, Scalar, YamlDocument, YamlError, YamlPath};

/// The number of bytes at the start of a file that the binary check reads.
pub const BINARY_PROBE_LEN: usize = 8 * 1024;

/// The keys whose value makes a mapping a kubeconfig when it is a list of
/// maps with `name`.
const NAMED_LIST_KEYS: [&str; 3] = ["clusters", "users", "contexts"];

/// The class of a listed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Class {
    /// The file is a kubeconfig.
    Kubeconfig,
    /// The file has no content: no text, only comments, or an empty mapping.
    Empty,
    /// The file has content that is not a kubeconfig.
    NotKubeconfig(NotKubeconfigReason),
    /// The file is not valid YAML. The error holds no text of the file.
    YamlError(YamlError),
    /// The file is larger than the size limit.
    TooLarge,
    /// The file cannot be read.
    Unreadable(ReadProblem),
}

/// Why a file is not a kubeconfig.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotKubeconfigReason {
    /// The first 8 KiB hold a NUL byte.
    Binary,
    /// The text is not valid UTF-8.
    NotUtf8,
    /// The document root is a sequence or a scalar.
    NotAMapping,
    /// The mapping has no `kind: Config` and no `clusters`, `users` or
    /// `contexts` list of maps with `name`.
    NoKubeconfigKeys,
}

/// Why a file cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadProblem {
    /// The path does not exist.
    NotFound,
    /// The user has no permission to read the path.
    PermissionDenied,
    /// The path is a folder or another entry that is not a regular file.
    NotAFile,
    /// Another IO error.
    Other(io::ErrorKind),
}

impl From<io::ErrorKind> for ReadProblem {
    fn from(kind: io::ErrorKind) -> Self {
        match kind {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            io::ErrorKind::IsADirectory => Self::NotAFile,
            other => Self::Other(other),
        }
    }
}

/// Read the file at `path` and return its class.
///
/// The check follows symlinks. It reads at most `size_limit` bytes plus
/// one, so a file that grows during the read cannot use more memory.
pub(crate) fn classify_file(path: &Path, size_limit: u64) -> Class {
    match read_limited(path, size_limit) {
        Ok(Some(bytes)) => classify_bytes(&bytes),
        Ok(None) => Class::TooLarge,
        Err(problem) => Class::Unreadable(problem),
    }
}

/// Return true when a folder scan skips the file at `path`: the file is
/// larger than `size_limit`, or its first [`BINARY_PROBE_LEN`] bytes hold a
/// NUL byte. A file that cannot be read is not skipped, so the scan lists it
/// as unreadable.
pub(crate) fn scan_skips(path: &Path, size_limit: u64) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if metadata.len() > size_limit {
        return true;
    }
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut probe = Vec::with_capacity(BINARY_PROBE_LEN);
    match file.take(BINARY_PROBE_LEN as u64).read_to_end(&mut probe) {
        Ok(_) => is_binary(&probe),
        Err(_) => false,
    }
}

/// Return the bytes of the regular file at `path`, or `None` when the file
/// is larger than `size_limit`.
fn read_limited(path: &Path, size_limit: u64) -> Result<Option<Vec<u8>>, ReadProblem> {
    let metadata = std::fs::metadata(path).map_err(|error| ReadProblem::from(error.kind()))?;
    if !metadata.is_file() {
        return Err(ReadProblem::NotAFile);
    }
    if metadata.len() > size_limit {
        return Ok(None);
    }
    let file = File::open(path).map_err(|error| ReadProblem::from(error.kind()))?;
    let mut bytes = Vec::new();
    file.take(size_limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| ReadProblem::from(error.kind()))?;
    if bytes.len() as u64 > size_limit {
        return Ok(None);
    }
    Ok(Some(bytes))
}

/// Return the class of the file content `bytes`.
pub fn classify_bytes(bytes: &[u8]) -> Class {
    if is_binary(bytes) {
        return Class::NotKubeconfig(NotKubeconfigReason::Binary);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => classify_text(text),
        Err(_) => Class::NotKubeconfig(NotKubeconfigReason::NotUtf8),
    }
}

/// Return true when the first [`BINARY_PROBE_LEN`] bytes hold a NUL byte.
pub(crate) fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(BINARY_PROBE_LEN).any(|&byte| byte == 0)
}

/// Return the class of the YAML text `text`.
///
/// A kubeconfig is one YAML document with a mapping root that has
/// `kind: Config`, or that has `clusters`, `users` or `contexts` as a
/// non-empty list in which every item is a mapping with a scalar `name`.
/// `kubectl` reads files without `kind` and `apiVersion`, so the other keys
/// are enough.
pub(crate) fn classify_text(text: &str) -> Class {
    let document = match YamlDocument::parse(text) {
        Ok(document) => document,
        Err(error) => return Class::YamlError(error),
    };
    let root = YamlPath::root();
    match document.node_kind(&root) {
        None => return Class::Empty,
        Some(NodeKind::Mapping) => {}
        Some(NodeKind::Sequence | NodeKind::Scalar) => {
            return Class::NotKubeconfig(NotKubeconfigReason::NotAMapping);
        }
    }
    if document.child_count(&root) == Some(0) {
        return Class::Empty;
    }
    let kind = document.scalar(&root.clone().key("kind"));
    if kind == Some(Scalar::String("Config".to_owned())) {
        return Class::Kubeconfig;
    }
    if NAMED_LIST_KEYS
        .iter()
        .any(|key| is_named_list(&document, &root.clone().key(*key)))
    {
        return Class::Kubeconfig;
    }
    Class::NotKubeconfig(NotKubeconfigReason::NoKubeconfigKeys)
}

/// Return true when the node at `path` is a non-empty sequence and every item
/// is a mapping with a scalar `name`.
fn is_named_list(document: &YamlDocument, path: &YamlPath) -> bool {
    if document.node_kind(path) != Some(NodeKind::Sequence) {
        return false;
    }
    let count = document.child_count(path).unwrap_or(0);
    count > 0
        && (0..count).all(|index| {
            let item = path.clone().index(index);
            document.node_kind(&item) == Some(NodeKind::Mapping)
                && document.node_kind(&item.key("name")) == Some(NodeKind::Scalar)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::test_support::TempFolder;
    use crate::yaml::SyntaxProblem;

    const REFERENCE: &str = include_str!("../../tests/fixtures/yaml/reference.yaml");

    #[test]
    fn file_with_kind_config_is_a_kubeconfig() {
        assert_eq!(classify_text(REFERENCE), Class::Kubeconfig);
        assert_eq!(
            classify_text("apiVersion: v1\nkind: Config\n"),
            Class::Kubeconfig
        );
    }

    #[test]
    fn each_named_list_alone_makes_a_kubeconfig() {
        for key in NAMED_LIST_KEYS {
            let text = format!("{key}:\n- name: one\n- name: two\n  extra: 1\n");
            assert_eq!(classify_text(&text), Class::Kubeconfig, "key {key}");
        }
    }

    #[test]
    fn flow_style_named_list_is_a_kubeconfig() {
        assert_eq!(
            classify_text("users: [{name: alice, user: {}}]\n"),
            Class::Kubeconfig
        );
    }

    #[test]
    fn other_yaml_is_not_a_kubeconfig() {
        for text in [
            "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: web\n",
            "kind: config\n",
            "kind: [Config]\n",
            "clusters: []\n",
            "clusters: dev\n",
            "clusters:\n- dev\n",
            "clusters:\n- name: dev\n- server: https://x.example.invalid\n",
            "users:\n- name:\n    first: alice\n",
            "contexts:\n  name: dev\n",
        ] {
            assert_eq!(
                classify_text(text),
                Class::NotKubeconfig(NotKubeconfigReason::NoKubeconfigKeys),
                "text {text:?}"
            );
        }
    }

    #[test]
    fn sequence_or_scalar_root_is_not_a_mapping() {
        for text in ["- name: dev\n", "just text\n", "42\n"] {
            assert_eq!(
                classify_text(text),
                Class::NotKubeconfig(NotKubeconfigReason::NotAMapping),
                "text {text:?}"
            );
        }
    }

    #[test]
    fn empty_text_comments_and_empty_mapping_are_empty() {
        for text in ["", "\n\n", "# only a comment\n", "{}\n", "---\n"] {
            assert_eq!(classify_text(text), Class::Empty, "text {text:?}");
        }
    }

    #[test]
    fn broken_yaml_is_a_yaml_error_with_position_and_no_input_text() {
        let text = "clusters:\n- name: \"MARKER5K9 secret-token\n";
        let class = classify_text(text);
        assert_eq!(
            class,
            Class::YamlError(YamlError::Syntax {
                line: 2,
                column: 9,
                problem: SyntaxProblem::UnterminatedString,
            })
        );
        let shown = format!("{class:?}");
        assert!(!shown.contains("MARKER5K9"), "{shown}");
        assert!(!shown.contains("secret-token"), "{shown}");
    }

    #[test]
    fn two_documents_are_a_yaml_error() {
        assert_eq!(
            classify_text("kind: Config\n---\nkind: Config\n"),
            Class::YamlError(YamlError::MultipleDocuments)
        );
    }

    #[test]
    fn nul_in_first_probe_bytes_is_binary() {
        let mut bytes = b"kind: Config\n".to_vec();
        bytes.push(0);
        assert_eq!(
            classify_bytes(&bytes),
            Class::NotKubeconfig(NotKubeconfigReason::Binary)
        );
    }

    #[test]
    fn nul_after_probe_bytes_is_not_binary() {
        let mut bytes = vec![b'#'; BINARY_PROBE_LEN];
        bytes.push(0);
        assert!(!is_binary(&bytes));
        bytes[BINARY_PROBE_LEN - 1] = 0;
        assert!(is_binary(&bytes));
    }

    #[test]
    fn invalid_utf8_is_not_text() {
        assert_eq!(
            classify_bytes(b"kind: \xff\xfe\n"),
            Class::NotKubeconfig(NotKubeconfigReason::NotUtf8)
        );
    }

    #[test]
    fn file_at_limit_is_read_and_file_over_limit_is_too_large() {
        let folder = TempFolder::new();
        let text = "kind: Config\n";
        let path = folder.write("config", text);
        let size = text.len() as u64;
        assert_eq!(classify_file(&path, size), Class::Kubeconfig);
        assert_eq!(classify_file(&path, size - 1), Class::TooLarge);
    }

    #[test]
    fn scan_skips_large_and_binary_files_only() {
        let folder = TempFolder::new();
        let text = folder.write("text", "kind: Config\n");
        let binary = folder.write("binary", b"kind: Config\n\0");
        let mut late_nul = vec![b'#'; BINARY_PROBE_LEN];
        late_nul.push(0);
        let late = folder.write("late-nul", &late_nul);
        assert!(!scan_skips(&text, 1024));
        assert!(scan_skips(&text, 5));
        assert!(scan_skips(&binary, 1024));
        assert!(!scan_skips(&late, 1 << 20));
        assert!(!scan_skips(&folder.path().join("missing"), 1024));
    }

    #[test]
    fn missing_file_is_unreadable_not_found() {
        let folder = TempFolder::new();
        assert_eq!(
            classify_file(&folder.path().join("missing"), 1024),
            Class::Unreadable(ReadProblem::NotFound)
        );
    }

    #[test]
    fn folder_is_unreadable_not_a_file() {
        let folder = TempFolder::new();
        assert_eq!(
            classify_file(folder.path(), 1024),
            Class::Unreadable(ReadProblem::NotAFile)
        );
    }

    #[cfg(unix)]
    #[test]
    fn file_without_read_permission_is_unreadable() {
        use std::os::unix::fs::PermissionsExt;

        let folder = TempFolder::new();
        let path = folder.write("config", "kind: Config\n");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))
            .expect("set permissions");
        // The root user can open every file. Then the test has nothing to check.
        let can_open = File::open(&path).is_ok();
        let class = classify_file(&path, 1024);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .expect("restore permissions");
        if !can_open {
            assert_eq!(class, Class::Unreadable(ReadProblem::PermissionDenied));
        }
    }

    #[test]
    fn io_error_kinds_map_to_read_problems() {
        assert_eq!(
            ReadProblem::from(io::ErrorKind::NotFound),
            ReadProblem::NotFound
        );
        assert_eq!(
            ReadProblem::from(io::ErrorKind::PermissionDenied),
            ReadProblem::PermissionDenied
        );
        assert_eq!(
            ReadProblem::from(io::ErrorKind::IsADirectory),
            ReadProblem::NotAFile
        );
        assert_eq!(
            ReadProblem::from(io::ErrorKind::Interrupted),
            ReadProblem::Other(io::ErrorKind::Interrupted)
        );
    }
}
