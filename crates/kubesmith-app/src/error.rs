//! The error type of all commands.

use std::fmt;

use serde::Serialize;

/// The kind of a command error. The JSON form is a kebab-case string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum AppErrorKind {
    /// The requested item does not exist.
    NotFound,
    /// The caller gave an argument that is not valid.
    InvalidInput,
    /// A file or stream operation failed.
    Io,
    /// An unexpected failure in kubesmith.
    Internal,
}

impl AppErrorKind {
    /// Return the kebab-case name of the kind. It is equal to the JSON form.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not-found",
            Self::InvalidInput => "invalid-input",
            Self::Io => "io",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for AppErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A failed command: the kind of the failure and a message for the user.
// The message must not contain secret values from a kubeconfig.
// `Debug` and `Display` show only the kind and the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AppError {
    kind: AppErrorKind,
    message: String,
}

impl AppError {
    /// Make an error of `kind` with a message for the user.
    pub fn new(kind: AppErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// Return the kind of the error.
    pub fn kind(&self) -> AppErrorKind {
        self.kind
    }

    /// Return the message of the error.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.kind, self.message)
    }
}

impl std::error::Error for AppError {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const ALL_KINDS: [AppErrorKind; 4] = [
        AppErrorKind::NotFound,
        AppErrorKind::InvalidInput,
        AppErrorKind::Io,
        AppErrorKind::Internal,
    ];

    #[test]
    fn error_json_has_exactly_kind_and_message() {
        let error = AppError::new(AppErrorKind::NotFound, "context dev is missing");
        let value = serde_json::to_value(&error).expect("AppError serializes");
        assert_eq!(
            value,
            json!({ "kind": "not-found", "message": "context dev is missing" })
        );
    }

    #[test]
    fn each_kind_serializes_in_kebab_case() {
        let expected = ["not-found", "invalid-input", "io", "internal"];
        for (kind, name) in ALL_KINDS.into_iter().zip(expected) {
            let value = serde_json::to_value(kind).expect("AppErrorKind serializes");
            assert_eq!(value, Value::String(name.to_owned()));
            assert_eq!(kind.as_str(), name);
        }
    }

    #[test]
    fn display_shows_kind_and_message() {
        let error = AppError::new(AppErrorKind::InvalidInput, "name is empty");
        assert_eq!(error.to_string(), "invalid-input: name is empty");
    }

    #[test]
    fn accessors_return_the_given_values() {
        for kind in ALL_KINDS {
            let message = format!("message of {kind}");
            let error = AppError::new(kind, message.clone());
            assert_eq!(error.kind(), kind);
            assert_eq!(error.message(), message);
        }
    }
}
