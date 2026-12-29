//! Browser-safe kubeconfig operations for the browser-only editor.
//!
//! This crate accepts owned bytes and returns safe DTOs. It has no filesystem,
//! process, watcher, HTTP or platform dependencies.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// A parsed browser document with revision-bound edits.
#[derive(Clone)]
pub struct BrowserDocument {
    bytes: Vec<u8>,
    revision: u64,
    summary: DocumentSummary,
}

impl fmt::Debug for BrowserDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrowserDocument")
            .field("byte_len", &self.bytes.len())
            .field("revision", &self.revision)
            .field("summary", &self.summary)
            .finish()
    }
}

/// Safe document information used by a browser transport.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSummary {
    pub clusters: u32,
    pub users: u32,
    pub contexts: u32,
    pub current_context: Option<String>,
    pub sha256: String,
}

/// A safe operation result with no document text in errors.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSnapshot {
    pub revision: u64,
    pub summary: DocumentSummary,
    pub redacted_yaml: String,
}

/// Errors that are safe to display or serialize.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrowserCoreError {
    EmptyDocument,
    InvalidUtf8,
    InvalidYaml,
    StaleRevision { expected: u64, actual: u64 },
    UnsupportedEdit,
}

impl fmt::Display for BrowserCoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyDocument => formatter.write_str("document is empty"),
            Self::InvalidUtf8 => formatter.write_str("document is not valid UTF-8"),
            Self::InvalidYaml => formatter.write_str("document has invalid YAML"),
            Self::StaleRevision { .. } => formatter.write_str("document revision is stale"),
            Self::UnsupportedEdit => formatter.write_str("edit is not supported"),
        }
    }
}

impl std::error::Error for BrowserCoreError {}

impl BrowserDocument {
    /// Parse one kubeconfig byte buffer without reading external state.
    pub fn parse(bytes: &[u8]) -> Result<Self, BrowserCoreError> {
        if bytes.is_empty() {
            return Err(BrowserCoreError::EmptyDocument);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| BrowserCoreError::InvalidUtf8)?;
        let value: serde_json::Value =
            serde_saphyr::from_str(text).map_err(|_| BrowserCoreError::InvalidYaml)?;
        let summary = summarize(&value, bytes);
        Ok(Self {
            bytes: bytes.to_vec(),
            revision: 1,
            summary,
        })
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn summary(&self) -> &DocumentSummary {
        &self.summary
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Return a masked YAML view. Secret-looking scalar values are replaced.
    pub fn redacted_yaml(&self) -> String {
        redact_yaml(std::str::from_utf8(&self.bytes).unwrap_or_default())
    }

    pub fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            revision: self.revision,
            summary: self.summary.clone(),
            redacted_yaml: self.redacted_yaml(),
        }
    }

    /// Update the current context without accepting a stale revision.
    pub fn set_current_context(
        &mut self,
        expected_revision: u64,
        context: &str,
    ) -> Result<(), BrowserCoreError> {
        if expected_revision != self.revision {
            return Err(BrowserCoreError::StaleRevision {
                expected: expected_revision,
                actual: self.revision,
            });
        }
        if context.trim().is_empty() || context.contains(['\n', '\r']) {
            return Err(BrowserCoreError::UnsupportedEdit);
        }
        let text = std::str::from_utf8(&self.bytes).map_err(|_| BrowserCoreError::InvalidUtf8)?;
        let mut replaced = false;
        let mut output = String::with_capacity(text.len() + context.len());
        for line in text.split_inclusive('\n') {
            if line.starts_with("current-context:") {
                output.push_str("current-context: ");
                output.push_str(context);
                output.push('\n');
                replaced = true;
            } else {
                output.push_str(line);
            }
        }
        if !replaced {
            output.push_str("current-context: ");
            output.push_str(context);
            output.push('\n');
        }
        let parsed = Self::parse(output.as_bytes())?;
        self.bytes = parsed.bytes;
        self.summary = parsed.summary;
        self.revision += 1;
        Ok(())
    }
}

fn summarize(value: &serde_json::Value, bytes: &[u8]) -> DocumentSummary {
    let map = value.as_object();
    let count = |key: &str, item: &str| {
        map.and_then(|root| root.get(key))
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|entry| {
                        entry
                            .get(item)
                            .and_then(serde_json::Value::as_str)
                            .is_some()
                    })
                    .count() as u32
            })
            .unwrap_or_default()
    };
    let current_context = map
        .and_then(|root| root.get("current-context"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let digest = Sha256::digest(bytes);
    DocumentSummary {
        clusters: count("clusters", "name"),
        users: count("users", "name"),
        contexts: count("contexts", "name"),
        current_context,
        sha256: format_digest(&digest),
    }
}

fn format_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn redact_yaml(text: &str) -> String {
    text.lines()
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            if lower.contains("token:")
                || lower.contains("password:")
                || lower.contains("client-key-data:")
                || lower.contains("client-certificate-data:")
            {
                line.split_once(':')
                    .map(|(key, _)| format!("{key}: <redacted>"))
                    .unwrap_or_else(|| line.to_owned())
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + if text.ends_with('\n') { "\n" } else { "" }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn parse_document(bytes: &[u8]) -> String {
    match BrowserDocument::parse(bytes) {
        Ok(document) => serde_json::to_string(&document.snapshot())
            .unwrap_or_else(|_| r#"{"error":"serialization failure"}"#.to_owned()),
        Err(error) => serde_json::json!({ "error": error.to_string() }).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] = br#"apiVersion: v1
clusters:
- name: dev
  cluster:
    server: https://dev.example.invalid
users:
- name: alice
  user:
    token: fictional-token
contexts:
- name: dev
  context:
    cluster: dev
    user: alice
current-context: dev
"#;

    #[test]
    fn parses_summary_and_hides_secret_values() {
        let document = BrowserDocument::parse(FIXTURE).unwrap();
        assert_eq!(document.summary().clusters, 1);
        assert_eq!(document.summary().users, 1);
        assert_eq!(document.summary().contexts, 1);
        assert_eq!(document.summary().current_context.as_deref(), Some("dev"));
        assert!(!document.redacted_yaml().contains("fictional-token"));
        assert!(document.redacted_yaml().contains("<redacted>"));
        assert_eq!(document.bytes(), FIXTURE);
    }

    #[test]
    fn edit_increments_revision_and_rejects_stale_revision() {
        let mut document = BrowserDocument::parse(FIXTURE).unwrap();
        document.set_current_context(1, "prod").unwrap();
        assert_eq!(document.revision(), 2);
        assert_eq!(document.summary().current_context.as_deref(), Some("prod"));
        assert_eq!(
            document.set_current_context(1, "dev"),
            Err(BrowserCoreError::StaleRevision {
                expected: 1,
                actual: 2
            })
        );
    }

    #[test]
    fn invalid_input_has_no_text_in_error() {
        let error = BrowserDocument::parse(b"clusters: [").unwrap_err();
        assert_eq!(error, BrowserCoreError::InvalidYaml);
        assert!(!error.to_string().contains("clusters"));
    }
}
