//! Read of one file with a size limit.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::Snapshot;

/// The largest file in bytes that a read accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadLimit(u64);

impl ReadLimit {
    /// The default limit: 5 MiB.
    pub const DEFAULT: Self = Self(5 * 1024 * 1024);

    /// Make a limit of `bytes` bytes.
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// Return the limit in bytes.
    pub const fn bytes(self) -> u64 {
        self.0
    }
}

impl Default for ReadLimit {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// An error of [`read`]. It holds the path that the caller gave.
#[derive(Debug)]
pub enum ReadError {
    /// The file does not exist.
    NotFound { path: PathBuf },
    /// The user cannot read the file or a folder on its path.
    PermissionDenied { path: PathBuf },
    /// The file is larger than the limit.
    TooLarge { path: PathBuf, limit: ReadLimit },
    /// The path is a folder.
    IsDirectory { path: PathBuf },
    /// The path is not a regular file, for example a pipe or a device.
    NotRegularFile { path: PathBuf },
    /// The content is not valid UTF-8.
    NotUtf8 { path: PathBuf },
    /// Another IO error.
    Io { path: PathBuf, source: io::Error },
}

impl ReadError {
    /// Map an IO error of `path` to the matching variant.
    fn from_io(path: &Path, source: io::Error) -> Self {
        let path = path.to_path_buf();
        match source.kind() {
            io::ErrorKind::NotFound => Self::NotFound { path },
            io::ErrorKind::PermissionDenied => Self::PermissionDenied { path },
            _ => Self::Io { path, source },
        }
    }

    /// Return the path of the file.
    pub fn path(&self) -> &Path {
        match self {
            Self::NotFound { path }
            | Self::PermissionDenied { path }
            | Self::TooLarge { path, .. }
            | Self::IsDirectory { path }
            | Self::NotRegularFile { path }
            | Self::NotUtf8 { path }
            | Self::Io { path, .. } => path,
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path().display();
        match self {
            Self::NotFound { .. } => write!(formatter, "file {path} does not exist"),
            Self::PermissionDenied { .. } => {
                write!(formatter, "permission denied to read file {path}")
            }
            Self::TooLarge { limit, .. } => write!(
                formatter,
                "file {path} is larger than the limit of {} bytes",
                limit.bytes()
            ),
            Self::IsDirectory { .. } => write!(formatter, "path {path} is a folder"),
            Self::NotRegularFile { .. } => write!(formatter, "path {path} is not a regular file"),
            Self::NotUtf8 { .. } => write!(formatter, "file {path} is not valid UTF-8"),
            Self::Io { source, .. } => write!(formatter, "cannot read file {path}: {source}"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Read the file at `path` as UTF-8 text and return it with its snapshot.
///
/// The read follows symlinks. It refuses a file larger than `limit` before it
/// reads the content, and it stops after `limit + 1` bytes when the file grows
/// during the read.
pub fn read(path: &Path, limit: ReadLimit) -> Result<(String, Snapshot), ReadError> {
    let real_path = fs::canonicalize(path).map_err(|error| ReadError::from_io(path, error))?;
    let metadata = fs::metadata(&real_path).map_err(|error| ReadError::from_io(path, error))?;
    check_kind_and_size(path, &metadata, limit)?;

    let file = File::open(&real_path).map_err(|error| ReadError::from_io(path, error))?;
    let metadata = file
        .metadata()
        .map_err(|error| ReadError::from_io(path, error))?;
    check_kind_and_size(path, &metadata, limit)?;
    let snapshot = Snapshot::from_metadata(real_path, &metadata);

    let bytes = read_at_most(file, metadata.len(), limit)
        .map_err(|error| ReadError::from_io(path, error))?
        .ok_or_else(|| ReadError::TooLarge {
            path: path.to_path_buf(),
            limit,
        })?;
    let text = String::from_utf8(bytes).map_err(|_| ReadError::NotUtf8 {
        path: path.to_path_buf(),
    })?;
    Ok((text, snapshot))
}

/// Return an error when `metadata` is not a regular file or is larger than `limit`.
fn check_kind_and_size(
    path: &Path,
    metadata: &fs::Metadata,
    limit: ReadLimit,
) -> Result<(), ReadError> {
    let path = path.to_path_buf();
    if metadata.is_dir() {
        return Err(ReadError::IsDirectory { path });
    }
    if !metadata.is_file() {
        return Err(ReadError::NotRegularFile { path });
    }
    if metadata.len() > limit.bytes() {
        return Err(ReadError::TooLarge { path, limit });
    }
    Ok(())
}

/// Read up to `limit` bytes from `source`. Return `None` when it has more.
/// `expected_len` only sets the first capacity of the buffer.
fn read_at_most(
    source: impl Read,
    expected_len: u64,
    limit: ReadLimit,
) -> io::Result<Option<Vec<u8>>> {
    let capacity = usize::try_from(expected_len.min(limit.bytes())).unwrap_or(0);
    let mut bytes = Vec::with_capacity(capacity);
    source
        .take(limit.bytes().saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit.bytes() {
        return Ok(None);
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "apiVersion: v1\nkind: Config\ncurrent-context: dev\n";

    #[test]
    fn read_returns_text_and_snapshot() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, CONFIG).unwrap();

        let (text, snapshot) = read(&path, ReadLimit::default()).unwrap();

        assert_eq!(text, CONFIG);
        assert_eq!(snapshot.len(), CONFIG.len() as u64);
        assert!(!snapshot.is_empty());
        assert_eq!(snapshot.real_path(), fs::canonicalize(&path).unwrap());
        let metadata = fs::metadata(&path).unwrap();
        assert_eq!(snapshot.modified(), metadata.modified().ok());
        assert_eq!(snapshot.permissions(), &metadata.permissions());
    }

    #[test]
    fn file_over_the_default_limit_is_too_large() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, vec![b'a'; 6 * 1024 * 1024]).unwrap();

        let error = read(&path, ReadLimit::default()).unwrap_err();

        assert!(
            matches!(&error, ReadError::TooLarge { path: p, limit } if *p == path && *limit == ReadLimit::DEFAULT),
            "{error:?}"
        );
    }

    #[test]
    fn file_of_exactly_the_limit_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, "12345").unwrap();

        let (text, _) = read(&path, ReadLimit::new(5)).unwrap();

        assert_eq!(text, "12345");
        let error = read(&path, ReadLimit::new(4)).unwrap_err();
        assert!(matches!(error, ReadError::TooLarge { .. }), "{error:?}");
    }

    #[test]
    fn source_that_grows_past_the_limit_is_cut_after_limit_plus_one() {
        let source = io::repeat(b'a');

        let result = read_at_most(source, 3, ReadLimit::new(10)).unwrap();

        assert_eq!(result, None);
    }

    #[test]
    fn source_within_the_limit_is_read_in_full() {
        let result = read_at_most(&b"kind"[..], 100, ReadLimit::new(4)).unwrap();

        assert_eq!(result.as_deref(), Some(&b"kind"[..]));
    }

    #[test]
    fn missing_file_is_not_found() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("missing");

        let error = read(&path, ReadLimit::default()).unwrap_err();

        assert!(matches!(&error, ReadError::NotFound { path: p } if *p == path));
    }

    #[cfg(unix)]
    #[test]
    fn large_file_is_refused_from_its_length_before_it_is_opened() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        let file = File::create(&path).unwrap();
        // A sparse file: the length is large, but the disk holds no data.
        file.set_len(ReadLimit::DEFAULT.bytes() + (1 << 40))
            .unwrap();
        // An open fails for a user who is not root, so only the length check gives `TooLarge`.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();

        let error = read(&path, ReadLimit::default()).unwrap_err();

        assert!(matches!(error, ReadError::TooLarge { .. }), "{error:?}");
    }

    #[test]
    fn length_check_refuses_metadata_over_the_limit() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        File::create(&path).unwrap().set_len(11).unwrap();
        let metadata = fs::metadata(&path).unwrap();

        let over = check_kind_and_size(&path, &metadata, ReadLimit::new(10));
        let equal = check_kind_and_size(&path, &metadata, ReadLimit::new(11));

        assert!(matches!(over, Err(ReadError::TooLarge { .. })), "{over:?}");
        assert!(equal.is_ok(), "{equal:?}");
    }

    #[cfg(unix)]
    #[test]
    fn pipe_is_refused_without_a_wait() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        if !crate::files::make_fifo(&path) {
            eprintln!("skip: the program mkfifo is missing");
            return;
        }

        let error = read(&path, ReadLimit::default()).unwrap_err();

        assert!(
            matches!(error, ReadError::NotRegularFile { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn folder_is_refused() {
        let folder = tempfile::tempdir().unwrap();

        let error = read(folder.path(), ReadLimit::default()).unwrap_err();

        assert!(matches!(error, ReadError::IsDirectory { .. }), "{error:?}");
    }

    #[test]
    fn invalid_utf8_is_refused_without_content_in_the_message() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, b"token: secret-\xff-value\n").unwrap();

        let error = read(&path, ReadLimit::default()).unwrap_err();

        assert!(matches!(error, ReadError::NotUtf8 { .. }), "{error:?}");
        assert!(!error.to_string().contains("secret"));
        assert!(!format!("{error:?}").contains("secret"));
    }

    #[cfg(unix)]
    #[test]
    fn read_through_a_symlink_reports_the_real_path() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("real-config");
        let link = folder.path().join("config");
        fs::write(&target, CONFIG).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let (text, snapshot) = read(&link, ReadLimit::default()).unwrap();

        assert_eq!(text, CONFIG);
        assert_eq!(snapshot.real_path(), fs::canonicalize(&target).unwrap());
    }

    #[test]
    fn io_errors_map_to_variants_with_the_path() {
        let path = Path::new("config");

        let not_found = ReadError::from_io(path, io::ErrorKind::NotFound.into());
        let denied = ReadError::from_io(path, io::ErrorKind::PermissionDenied.into());
        let other = ReadError::from_io(path, io::ErrorKind::Interrupted.into());

        assert!(matches!(not_found, ReadError::NotFound { .. }));
        assert!(matches!(denied, ReadError::PermissionDenied { .. }));
        assert!(matches!(other, ReadError::Io { .. }));
        assert_eq!(other.path(), path);
        assert_eq!(denied.to_string(), "permission denied to read file config");
    }
}
