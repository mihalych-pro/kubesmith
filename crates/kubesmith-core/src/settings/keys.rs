//! The settings keys with their types, defaults and checks.

use std::fmt;

use super::secret_env_patterns::SecretEnvPatterns;
use super::types::{ColorDepth, LanguageSetting, ThemeMode, ThemeSchemeSource, check_globs};
use crate::discovery::{DEFAULT_BACKUP_PATTERNS, DEFAULT_MAX_DEPTH};
use crate::theme::find_scheme;

/// A settings key. Each key has a section and a name, for example
/// `general.language`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// `general.language`: `system` or a language code.
    Language,
    /// `appearance.mode`: `system`, `light` or `dark`.
    ThemeMode,
    DarkScheme,
    LightScheme,
    TuiSchemeSource,
    TuiScheme,
    TuiColorDepth,
    /// `sources.files`: kubeconfig files to open.
    SourceFiles,
    /// `sources.folders`: folders to scan.
    SourceFolders,
    /// `sources.recent`: recently opened sources, the newest first.
    RecentSources,
    /// `files.max_depth`: the depth of a folder scan, from 1 to `i64::MAX`.
    MaxDepth,
    /// `files.ignore`: glob patterns of files that a scan skips.
    Ignore,
    /// `files.backup_patterns`: glob patterns that mark a backup file.
    BackupPatterns,
    /// `files.backup_before_first_write`: make a backup before the first write.
    BackupBeforeFirstWrite,
    /// `files.read_only`: do not write kubeconfig files.
    ReadOnly,
    /// `secrets.arg_patterns`: a user list of patterns of secret flags in
    /// exec `args`. It has no built-in value in the settings.
    SecretArgPatterns,
    /// `secrets.env_patterns`: a user list of patterns of secret names in exec `env`.
    SecretEnvPatterns,
    /// `web.password`: the password used by the web and network MCP listeners.
    WebPassword,
}

/// The kind of value that a key holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ValueKind {
    Language,
    Theme,
    Scheme,
    SchemeSource,
    ColorDepth,
    Bool,
    Count,
    List,
    Secret,
}

impl Key {
    /// All keys, in the order of the sections.
    pub const ALL: [Key; 18] = [
        Key::Language,
        Key::ThemeMode,
        Key::DarkScheme,
        Key::LightScheme,
        Key::TuiSchemeSource,
        Key::TuiScheme,
        Key::TuiColorDepth,
        Key::SourceFiles,
        Key::SourceFolders,
        Key::RecentSources,
        Key::MaxDepth,
        Key::Ignore,
        Key::BackupPatterns,
        Key::BackupBeforeFirstWrite,
        Key::ReadOnly,
        Key::SecretArgPatterns,
        Key::SecretEnvPatterns,
        Key::WebPassword,
    ];

    /// Return the section of the key, for example `general`.
    pub fn section(self) -> &'static str {
        match self {
            Key::Language => "general",
            Key::ThemeMode => "appearance",
            Key::DarkScheme | Key::LightScheme => "appearance",
            Key::TuiSchemeSource | Key::TuiScheme | Key::TuiColorDepth => "tui",
            Key::SourceFiles | Key::SourceFolders | Key::RecentSources => "sources",
            Key::MaxDepth
            | Key::Ignore
            | Key::BackupPatterns
            | Key::BackupBeforeFirstWrite
            | Key::ReadOnly => "files",
            Key::SecretArgPatterns | Key::SecretEnvPatterns => "secrets",
            Key::WebPassword => "web",
        }
    }

    /// Return the name of the key in its section, for example `language`.
    pub fn name(self) -> &'static str {
        match self {
            Key::Language => "language",
            Key::ThemeMode => "mode",
            Key::DarkScheme => "dark_scheme",
            Key::LightScheme => "light_scheme",
            Key::TuiSchemeSource => "scheme_source",
            Key::TuiScheme => "scheme",
            Key::TuiColorDepth => "color_depth",
            Key::SourceFiles => "files",
            Key::SourceFolders => "folders",
            Key::RecentSources => "recent",
            Key::MaxDepth => "max_depth",
            Key::Ignore => "ignore",
            Key::BackupPatterns => "backup_patterns",
            Key::BackupBeforeFirstWrite => "backup_before_first_write",
            Key::ReadOnly => "read_only",
            Key::SecretArgPatterns => "arg_patterns",
            Key::SecretEnvPatterns => "env_patterns",
            Key::WebPassword => "password",
        }
    }

    /// Return the built-in default, or `None` for a key without one.
    pub fn default_value(self) -> Option<Value> {
        let value = match self {
            Key::Language => Value::Language(LanguageSetting::System),
            Key::ThemeMode => Value::Theme(ThemeMode::System),
            Key::DarkScheme => Value::Scheme("kubesmith-dark".to_owned()),
            Key::LightScheme => Value::Scheme("kubesmith-light".to_owned()),
            Key::TuiSchemeSource => Value::SchemeSource(ThemeSchemeSource::Terminal),
            Key::TuiScheme => Value::Scheme("kubesmith-dark".to_owned()),
            Key::TuiColorDepth => Value::ColorDepth(ColorDepth::Auto),
            Key::SourceFiles | Key::SourceFolders | Key::RecentSources | Key::Ignore => {
                Value::List(Vec::new())
            }
            Key::MaxDepth => Value::Count(DEFAULT_MAX_DEPTH),
            Key::BackupPatterns => Value::List(
                DEFAULT_BACKUP_PATTERNS
                    .iter()
                    .map(|pattern| (*pattern).to_owned())
                    .collect(),
            ),
            Key::BackupBeforeFirstWrite => Value::Bool(true),
            Key::ReadOnly => Value::Bool(false),
            Key::SecretArgPatterns | Key::SecretEnvPatterns | Key::WebPassword => return None,
        };
        Some(value)
    }

    /// Return the kind of value of the key.
    pub(super) fn kind(self) -> ValueKind {
        match self {
            Key::Language => ValueKind::Language,
            Key::ThemeMode => ValueKind::Theme,
            Key::DarkScheme | Key::LightScheme | Key::TuiScheme => ValueKind::Scheme,
            Key::TuiSchemeSource => ValueKind::SchemeSource,
            Key::TuiColorDepth => ValueKind::ColorDepth,
            Key::MaxDepth => ValueKind::Count,
            Key::BackupBeforeFirstWrite | Key::ReadOnly => ValueKind::Bool,
            Key::SourceFiles
            | Key::SourceFolders
            | Key::RecentSources
            | Key::Ignore
            | Key::BackupPatterns
            | Key::SecretArgPatterns
            | Key::SecretEnvPatterns => ValueKind::List,
            Key::WebPassword => ValueKind::Secret,
        }
    }

    /// Check that `value` is allowed for the key.
    ///
    /// # Errors
    ///
    /// Returns the [`ValueProblem`] of the first rule that `value` breaks.
    pub fn check(self, value: &Value) -> Result<(), ValueProblem> {
        match (self.kind(), value) {
            (ValueKind::Language, Value::Language(_))
            | (ValueKind::Theme, Value::Theme(_))
            | (ValueKind::SchemeSource, Value::SchemeSource(_))
            | (ValueKind::ColorDepth, Value::ColorDepth(_))
            | (ValueKind::Bool, Value::Bool(_)) => Ok(()),
            (ValueKind::Scheme, Value::Scheme(id)) if find_scheme(id).is_some() => Ok(()),
            (ValueKind::Count, Value::Count(count)) => {
                // TOML and YAML integers hold 64-bit signed values.
                if *count >= 1 && i64::try_from(*count).is_ok() {
                    Ok(())
                } else {
                    Err(ValueProblem::NotAllowed)
                }
            }
            (ValueKind::List, Value::List(items)) => self.check_list(items),
            (ValueKind::Secret, Value::Secret(_)) => Ok(()),
            _ => Err(ValueProblem::WrongType),
        }
    }

    /// Check the items of a list key.
    fn check_list(self, items: &[String]) -> Result<(), ValueProblem> {
        if self == Key::SecretEnvPatterns {
            return SecretEnvPatterns::new(items).map(|_| ());
        }
        if let Some(index) = items.iter().position(String::is_empty) {
            return Err(ValueProblem::EmptyItem { index });
        }
        match self {
            Key::Ignore | Key::BackupPatterns => {
                check_globs(items).map_err(|index| ValueProblem::InvalidPattern { index })
            }
            _ => Ok(()),
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.section(), self.name())
    }
}

/// The value of a settings key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// The value of `general.language`.
    Language(LanguageSetting),
    /// The value of `appearance.mode`.
    Theme(ThemeMode),
    /// A scheme catalog identifier.
    Scheme(String),
    /// The source used by the terminal UI.
    SchemeSource(ThemeSchemeSource),
    /// The terminal color depth.
    ColorDepth(ColorDepth),
    /// A boolean.
    Bool(bool),
    /// A positive integer.
    Count(usize),
    /// A list of strings: paths or patterns, as written in the file.
    List(Vec<String>),
    /// A secret string. Its debug output is redacted.
    Secret(SecretString),
}

/// A secret string stored in settings.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    /// Create a secret string from its plain value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Return the plain value at the startup boundary.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[redacted]")
    }
}

/// The reason why a value is not allowed for a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueProblem {
    /// The value has the wrong type for the key.
    WrongType,
    /// The value has the right type, but the key does not allow it, for
    /// example an unknown language or a depth below 1.
    NotAllowed,
    /// The list item at `index` is an empty string.
    EmptyItem {
        /// The position of the item, starting at 0.
        index: usize,
    },
    /// The pattern at `index` is not a valid glob. `None` means that the
    /// patterns together are too large to compile.
    InvalidPattern {
        /// The position of the pattern, starting at 0.
        index: Option<usize>,
    },
}

impl fmt::Display for ValueProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongType => formatter.write_str("the value has the wrong type"),
            Self::NotAllowed => formatter.write_str("the value is not allowed"),
            Self::EmptyItem { index } => write!(formatter, "item {} is empty", index + 1),
            Self::InvalidPattern { index: Some(index) } => {
                write!(formatter, "pattern {} is not a valid glob", index + 1)
            }
            Self::InvalidPattern { index: None } => {
                formatter.write_str("the patterns are too large to compile")
            }
        }
    }
}

impl std::error::Error for ValueProblem {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::Language;

    #[test]
    fn check_refuses_a_value_of_another_type() {
        assert_eq!(
            Key::Language.check(&Value::Theme(ThemeMode::Dark)),
            Err(ValueProblem::WrongType)
        );
        assert_eq!(
            Key::ReadOnly.check(&Value::Count(1)),
            Err(ValueProblem::WrongType)
        );
        assert_eq!(
            Key::Ignore.check(&Value::Bool(true)),
            Err(ValueProblem::WrongType)
        );
        assert_eq!(
            Key::Language.check(&Value::Language(LanguageSetting::Fixed(Language::Ru))),
            Ok(())
        );
    }

    #[test]
    fn check_refuses_depth_zero_and_depths_that_a_file_cannot_hold() {
        assert_eq!(
            Key::MaxDepth.check(&Value::Count(0)),
            Err(ValueProblem::NotAllowed)
        );
        assert_eq!(Key::MaxDepth.check(&Value::Count(7)), Ok(()));
        let largest = usize::try_from(i64::MAX).unwrap_or(usize::MAX);
        assert_eq!(Key::MaxDepth.check(&Value::Count(largest)), Ok(()));
        if largest < usize::MAX {
            assert_eq!(
                Key::MaxDepth.check(&Value::Count(largest + 1)),
                Err(ValueProblem::NotAllowed)
            );
            assert_eq!(
                Key::MaxDepth.check(&Value::Count(usize::MAX)),
                Err(ValueProblem::NotAllowed)
            );
        }
    }

    #[test]
    fn check_refuses_empty_items_and_invalid_globs() {
        let list = |items: &[&str]| Value::List(items.iter().map(|s| (*s).to_owned()).collect());
        assert_eq!(
            Key::SourceFiles.check(&list(&["/a", ""])),
            Err(ValueProblem::EmptyItem { index: 1 })
        );
        assert_eq!(
            Key::Ignore.check(&list(&["*.tmp", "[z-a]"])),
            Err(ValueProblem::InvalidPattern { index: Some(1) })
        );
        assert_eq!(
            Key::BackupPatterns.check(&list(&["[z-a]"])),
            Err(ValueProblem::InvalidPattern { index: Some(0) })
        );
        // Secret patterns and paths are not globs.
        assert_eq!(Key::SecretArgPatterns.check(&list(&["[z-a]"])), Ok(()));
        assert_eq!(Key::SourceFolders.check(&list(&["[z-a]"])), Ok(()));
    }
}
