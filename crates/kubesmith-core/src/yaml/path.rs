//! Paths to nodes and scalar values of a YAML document.

use std::fmt;

/// One step of a [`YamlPath`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSegment {
    /// A mapping key. The key is matched as an exact string.
    Key(String),
    /// A sequence index, starting at 0.
    Index(usize),
}

/// The address of a node: a list of mapping keys and sequence indexes.
///
/// The empty path addresses the document root. A key needs no escaping,
/// so keys with dots, colons or slashes work as they are.
///
/// ```
/// use kubesmith_core::yaml::YamlPath;
///
/// let server = YamlPath::root()
///     .key("clusters")
///     .index(0)
///     .key("cluster")
///     .key("server");
/// assert_eq!(server.segments().len(), 4);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YamlPath {
    segments: Vec<PathSegment>,
}

impl YamlPath {
    /// Return the empty path, which addresses the document root.
    pub fn root() -> Self {
        Self::default()
    }

    /// Return this path with the mapping key `key` added at the end.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.segments.push(PathSegment::Key(key.into()));
        self
    }

    /// Return this path with the sequence index `index` added at the end.
    pub fn index(mut self, index: usize) -> Self {
        self.segments.push(PathSegment::Index(index));
        self
    }

    /// Return the segments of this path, from the root to the node.
    pub fn segments(&self) -> &[PathSegment] {
        &self.segments
    }
}

/// A scalar value of a kubeconfig.
///
/// `Debug` shows only the length of a string, because a string can hold a
/// token or a key.
#[derive(Clone, PartialEq, Eq)]
pub enum Scalar {
    /// A string. It is written with quotes when it looks like another type.
    String(String),
    /// A YAML boolean.
    Bool(bool),
    /// A YAML integer.
    Integer(i64),
}

impl fmt::Debug for Scalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(text) => write!(f, "String(<{} bytes>)", text.len()),
            Self::Bool(value) => write!(f, "Bool({value})"),
            Self::Integer(value) => write!(f, "Integer({value})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_adds_segments_in_order() {
        let path = YamlPath::root().key("users").index(2).key("a.b:c/d");
        assert_eq!(
            path.segments(),
            [
                PathSegment::Key("users".to_owned()),
                PathSegment::Index(2),
                PathSegment::Key("a.b:c/d".to_owned()),
            ]
        );
    }

    #[test]
    fn debug_of_string_scalar_hides_the_text() {
        let output = format!("{:?}", Scalar::String("fictional-token-MARKER".to_owned()));
        assert!(!output.contains("MARKER"), "{output}");
        assert_eq!(output, "String(<22 bytes>)");
    }

    #[test]
    fn debug_of_bool_and_integer_shows_the_value() {
        assert_eq!(format!("{:?}", Scalar::Bool(true)), "Bool(true)");
        assert_eq!(format!("{:?}", Scalar::Integer(-7)), "Integer(-7)");
    }
}
