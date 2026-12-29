//! Name patterns: glob patterns matched against the name of a file or folder.
//! Backup marks and ignore patterns use them.

use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use globset::{Glob, GlobSet, GlobSetBuilder};

/// The default backup patterns.
pub const DEFAULT_BACKUP_PATTERNS: [&str; 4] = ["*.bak*", "*.orig", "*~", "*.backup"];

/// A checked list of glob patterns.
///
/// A pattern is matched against the last name of a path only, never against
/// the folders of the path. The match is case-sensitive. The default value
/// is an empty list, which matches no name.
#[derive(Debug, Clone, Default)]
pub struct NamePatterns {
    set: GlobSet,
}

impl NamePatterns {
    /// Build the matcher from `patterns`. An empty list matches no name.
    ///
    /// # Errors
    ///
    /// Returns [`PatternError::InvalidGlob`] with the position of the first
    /// pattern that is not a valid glob, or [`PatternError::TooComplex`] when
    /// the patterns together are too large to compile.
    pub fn new<S: AsRef<str>>(patterns: &[S]) -> Result<Self, PatternError> {
        let mut builder = GlobSetBuilder::new();
        for (index, pattern) in patterns.iter().enumerate() {
            let glob =
                Glob::new(pattern.as_ref()).map_err(|_| PatternError::InvalidGlob { index })?;
            builder.add(glob);
        }
        let set = builder.build().map_err(|_| PatternError::TooComplex)?;
        Ok(Self { set })
    }

    /// Return the matcher of [`DEFAULT_BACKUP_PATTERNS`].
    pub fn default_backup() -> Self {
        // The default patterns are valid globs, so the empty fallback does not occur.
        Self::new(&DEFAULT_BACKUP_PATTERNS).unwrap_or_default()
    }

    /// Return true when the last name of `path` matches a pattern. A path
    /// without a last name, such as `/` or `..`, never matches.
    pub fn matches(&self, path: &Path) -> bool {
        path.file_name().is_some_and(|name| self.matches_name(name))
    }

    /// Return true when `name` matches a pattern.
    pub(crate) fn matches_name(&self, name: &OsStr) -> bool {
        self.set.is_match(Path::new(name))
    }
}

/// An error in a list of name patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternError {
    /// The pattern at `index` is not a valid glob.
    InvalidGlob {
        /// The position of the pattern in the list, starting at 0.
        index: usize,
    },
    /// The patterns together are too large to compile.
    TooComplex,
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGlob { index } => {
                write!(f, "pattern {} is not a valid glob", index + 1)
            }
            Self::TooComplex => f.write_str("the patterns are too large to compile"),
        }
    }
}

impl std::error::Error for PatternError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_backup_patterns_mark_common_backup_names() {
        let patterns = NamePatterns::default_backup();
        for name in [
            "config.bak-20261112",
            "config.bak",
            "config.orig",
            "config~",
            "config.backup",
            ".bak",
        ] {
            assert!(patterns.matches(Path::new(name)), "name {name}");
        }
    }

    #[test]
    fn default_backup_patterns_do_not_mark_other_names() {
        let patterns = NamePatterns::default_backup();
        for name in [
            "config",
            "config.yaml",
            "backup",
            "config.original",
            "config.BAK",
        ] {
            assert!(!patterns.matches(Path::new(name)), "name {name}");
        }
    }

    #[test]
    fn patterns_match_the_last_name_and_not_the_folders() {
        let patterns = NamePatterns::default_backup();
        assert!(patterns.matches(Path::new("/home/fictional/.kube/config.orig")));
        assert!(!patterns.matches(Path::new("/old.bak/config")));
        assert!(!patterns.matches(Path::new("/")));
    }

    #[test]
    fn folder_name_matches_like_a_file_name() {
        let patterns = NamePatterns::new(&["old-*"]).expect("valid pattern");
        assert!(patterns.matches(Path::new("/team/old-2025")));
        assert!(patterns.matches_name(OsStr::new("old-2025")));
        assert!(!patterns.matches_name(OsStr::new("Old-2025")));
    }

    #[test]
    fn caller_patterns_replace_the_defaults() {
        let patterns = NamePatterns::new(&["config-*"]).expect("valid pattern");
        assert!(patterns.matches(Path::new("config-old")));
        assert!(!patterns.matches(Path::new("config.bak")));
    }

    #[test]
    fn empty_pattern_list_and_default_match_nothing() {
        let patterns = NamePatterns::new::<&str>(&[]).expect("empty list is valid");
        assert!(!patterns.matches(Path::new("config.bak")));
        assert!(!NamePatterns::default().matches(Path::new("config.bak")));
    }

    #[test]
    fn invalid_pattern_reports_its_position() {
        let error = NamePatterns::new(&["*.bak", "config[", "*~"]).unwrap_err();
        assert_eq!(error, PatternError::InvalidGlob { index: 1 });
        assert_eq!(error.to_string(), "pattern 2 is not a valid glob");
    }
}
