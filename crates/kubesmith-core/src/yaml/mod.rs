//! Lossless reading, editing and writing of one YAML document.
//!
//! A document renders back byte for byte when no edit was made. An edit
//! changes only the node at its path. Errors and `Debug` output hold no text
//! from the document.
//!
//! ```
//! use kubesmith_core::yaml::{Scalar, YamlDocument, YamlPath};
//!
//! let text = "current-context: dev # the default\nclusters: []\n";
//! let mut document = YamlDocument::parse(text).unwrap();
//! assert_eq!(document.render(), text);
//!
//! let path = YamlPath::root().key("current-context");
//! document.set_scalar(&path, Scalar::String("prod".to_owned())).unwrap();
//! assert_eq!(document.render(), "current-context: prod # the default\nclusters: []\n");
//! ```

mod document;
mod error;
mod path;
mod plain;

#[cfg(test)]
mod roundtrip_properties;

pub use document::{RootValue, YamlBatch, YamlDocument};
pub use error::{NodeKind, SyntaxProblem, YamlEditError, YamlError};
pub use path::{PathSegment, Scalar, YamlPath};
