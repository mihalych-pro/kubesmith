//! Problems of settings files: values from outside that the core cannot use.

use std::fmt;
use std::path::PathBuf;

use super::keys::{Key, ValueProblem};
use crate::files::ReadError;

/// A problem in one settings file. It holds no text of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The path of the file.
    pub file: PathBuf,
    /// Where the problem is in the file.
    pub place: ProblemPlace,
    /// What the problem is.
    pub kind: ProblemKind,
}

/// Where a problem is in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemPlace {
    /// The whole file.
    File,
    /// A line and a column, both starting at 1. The column counts characters.
    Position {
        /// The line.
        line: usize,
        /// The column.
        column: usize,
    },
    /// A section, for example `general`.
    Section(&'static str),
    /// A key.
    Key(Key),
}

/// What a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    /// The file cannot be read.
    Read(ReadFailure),
    /// The text is not valid TOML or YAML.
    Syntax,
    /// The root of a YAML file is not a mapping.
    RootNotMapping,
    /// A section is not a table or a mapping.
    SectionNotTable,
    /// A known key has a value that it does not allow.
    Value(ValueProblem),
}

impl ProblemKind {
    /// Return true when the problem stops a save of the file.
    pub fn blocks_save(self) -> bool {
        matches!(self, Self::Read(_) | Self::Syntax | Self::RootNotMapping)
    }
}

/// Why a file cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadFailure {
    /// The user has no permission to read the file.
    PermissionDenied,
    /// The file is larger than the limit of a settings file.
    TooLarge,
    /// The path is a folder, a pipe or a device.
    NotRegularFile,
    /// The content is not valid UTF-8.
    NotUtf8,
    /// Another IO error.
    Other,
}

impl From<&ReadError> for ReadFailure {
    fn from(error: &ReadError) -> Self {
        match error {
            ReadError::PermissionDenied { .. } => Self::PermissionDenied,
            ReadError::TooLarge { .. } => Self::TooLarge,
            ReadError::IsDirectory { .. } | ReadError::NotRegularFile { .. } => {
                Self::NotRegularFile
            }
            ReadError::NotUtf8 { .. } => Self::NotUtf8,
            ReadError::NotFound { .. } | ReadError::Io { .. } => Self::Other,
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.file.display())?;
        match self.place {
            ProblemPlace::File => {}
            ProblemPlace::Position { line, column } => {
                write!(formatter, ", line {line}, column {column}")?;
            }
            ProblemPlace::Section(section) => write!(formatter, ", section {section}")?,
            ProblemPlace::Key(key) => write!(formatter, ", key {key}")?,
        }
        let message = match self.kind {
            ProblemKind::Read(ReadFailure::PermissionDenied) => "permission denied".to_owned(),
            ProblemKind::Read(ReadFailure::TooLarge) => "the file is too large".to_owned(),
            ProblemKind::Read(ReadFailure::NotRegularFile) => {
                "the path is not a regular file".to_owned()
            }
            ProblemKind::Read(ReadFailure::NotUtf8) => "the file is not valid UTF-8".to_owned(),
            ProblemKind::Read(ReadFailure::Other) => "the file cannot be read".to_owned(),
            ProblemKind::Syntax => "invalid syntax".to_owned(),
            ProblemKind::RootNotMapping => "the root is not a mapping".to_owned(),
            ProblemKind::SectionNotTable => "the section is not a table".to_owned(),
            ProblemKind::Value(problem) => problem.to_string(),
        };
        write!(formatter, ": {message}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_the_file_the_place_and_the_problem() {
        let problem = Problem {
            file: PathBuf::from("/fictional/config.toml"),
            place: ProblemPlace::Key(Key::Language),
            kind: ProblemKind::Value(ValueProblem::NotAllowed),
        };
        assert_eq!(
            problem.to_string(),
            "/fictional/config.toml, key general.language: the value is not allowed"
        );
        let problem = Problem {
            place: ProblemPlace::Position { line: 1, column: 9 },
            kind: ProblemKind::Syntax,
            ..problem
        };
        assert_eq!(
            problem.to_string(),
            "/fictional/config.toml, line 1, column 9: invalid syntax"
        );
    }

    #[test]
    fn only_read_and_syntax_problems_block_a_save() {
        assert!(ProblemKind::Syntax.blocks_save());
        assert!(ProblemKind::RootNotMapping.blocks_save());
        assert!(ProblemKind::Read(ReadFailure::NotUtf8).blocks_save());
        assert!(!ProblemKind::SectionNotTable.blocks_save());
        assert!(!ProblemKind::Value(ValueProblem::WrongType).blocks_save());
    }
}
