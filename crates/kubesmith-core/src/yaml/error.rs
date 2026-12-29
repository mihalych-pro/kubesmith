//! Errors of the YAML document layer.
//!
//! No error holds text from the document. A kubeconfig holds tokens and keys,
//! and an error message can reach a log or the screen.

use std::fmt;

/// The class of a syntax error. Each class has a fixed message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxProblem {
    /// A quoted string has no closing quote.
    UnterminatedString,
    /// A flow sequence has no closing `]`.
    UnclosedFlowSequence,
    /// A flow mapping has no closing `}`.
    UnclosedFlowMapping,
    /// A token cannot start a node at its position.
    UnexpectedToken,
    /// Text after the document is not part of the document.
    ContentAfterDocument,
    /// Text follows the document end marker `...`.
    ContentAfterDocumentEnd,
    /// Collections are nested deeper than the parser allows.
    NestedTooDeeply,
    /// Any other syntax error.
    Other,
}

impl fmt::Display for SyntaxProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::UnterminatedString => "unterminated quoted string",
            Self::UnclosedFlowSequence => "flow sequence has no closing ']'",
            Self::UnclosedFlowMapping => "flow mapping has no closing '}'",
            Self::UnexpectedToken => "unexpected token",
            Self::ContentAfterDocument => "content after the document cannot be parsed",
            Self::ContentAfterDocumentEnd => "content after the document end marker",
            Self::NestedTooDeeply => "collections are nested too deeply",
            Self::Other => "invalid YAML syntax",
        };
        f.write_str(message)
    }
}

/// An error from [`YamlDocument::parse`](super::YamlDocument::parse).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YamlError {
    /// The text is not valid YAML.
    Syntax {
        /// Line of the problem, starting at 1.
        line: usize,
        /// Column of the problem in characters, starting at 1.
        column: usize,
        /// The class of the problem.
        problem: SyntaxProblem,
    },
    /// The text holds more than one YAML document.
    MultipleDocuments,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax {
                line,
                column,
                problem,
            } => write!(f, "line {line}, column {column}: {problem}"),
            Self::MultipleDocuments => f.write_str("the text holds more than one YAML document"),
        }
    }
}

impl std::error::Error for YamlError {}

/// The kind of node that an edit expects at a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    /// A mapping of keys to values.
    Mapping,
    /// A sequence of items.
    Sequence,
    /// A scalar value.
    Scalar,
}

impl fmt::Display for NodeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mapping => "mapping",
            Self::Sequence => "sequence",
            Self::Scalar => "scalar",
        })
    }
}

/// An error from an edit of a [`YamlDocument`](super::YamlDocument).
///
/// A `depth` is the number of path segments before the node at fault:
/// depth 0 is the document root, depth 1 is the node of the first segment.
/// After an error the document is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YamlEditError {
    /// The edit needs a path with at least one segment.
    EmptyPath,
    /// No node exists at this depth of the path.
    NotFound {
        /// Depth of the missing node.
        depth: usize,
    },
    /// The node at this depth has a different kind.
    WrongKind {
        /// Depth of the node.
        depth: usize,
        /// The kind that the edit needs.
        expected: NodeKind,
    },
    /// The key at this depth exists already.
    KeyExists {
        /// Depth of the existing node.
        depth: usize,
    },
    /// The node at this depth defines an anchor, so the edit cannot copy it.
    HasAnchor {
        /// Depth of the node.
        depth: usize,
    },
    /// The edited text does not parse again. The edit is discarded.
    InvalidResult,
}

impl fmt::Display for YamlEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPath => f.write_str("the edit needs a path with at least one segment"),
            Self::NotFound { depth } => write!(f, "no node at path depth {depth}"),
            Self::WrongKind { depth, expected } => {
                write!(f, "the node at path depth {depth} is not a {expected}")
            }
            Self::KeyExists { depth } => write!(f, "the key at path depth {depth} exists already"),
            Self::HasAnchor { depth } => {
                write!(f, "the node at path depth {depth} defines an anchor")
            }
            Self::InvalidResult => f.write_str("the edit gives text that does not parse"),
        }
    }
}

impl std::error::Error for YamlEditError {}
