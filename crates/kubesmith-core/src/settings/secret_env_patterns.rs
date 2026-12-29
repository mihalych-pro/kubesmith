//! Glob patterns for names of secret exec environment variables.

use std::fmt;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use super::keys::ValueProblem;

/// The names of exec environment variables to mask in Automatic mode.
/// The default masks all names.
#[derive(Clone, Default)]
pub struct SecretEnvPatterns {
    set: Option<GlobSet>,
}

impl SecretEnvPatterns {
    /// Build a case-insensitive matcher from a nonempty list of ASCII patterns.
    ///
    /// # Errors
    ///
    /// Returns the problem with the list or with the first invalid pattern.
    pub fn new<S: AsRef<str>>(patterns: &[S]) -> Result<Self, ValueProblem> {
        if patterns.is_empty() {
            return Err(ValueProblem::NotAllowed);
        }
        let mut builder = GlobSetBuilder::new();
        for (index, pattern) in patterns.iter().enumerate() {
            let pattern = pattern.as_ref();
            if pattern.is_empty() {
                return Err(ValueProblem::EmptyItem { index });
            }
            if !pattern.is_ascii() {
                return Err(ValueProblem::InvalidPattern { index: Some(index) });
            }
            let glob = GlobBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .map_err(|_| ValueProblem::InvalidPattern { index: Some(index) })?;
            builder.add(glob);
        }
        let set = builder
            .build()
            .map_err(|_| ValueProblem::InvalidPattern { index: None })?;
        Ok(Self { set: Some(set) })
    }

    /// Return true when a pattern matches the entire name.
    /// Always mask a name that contains a non-ASCII character.
    pub fn is_secret(&self, name: &str) -> bool {
        !name.is_ascii() || self.set.as_ref().is_none_or(|set| set.is_match(name))
    }
}

impl fmt::Debug for SecretEnvPatterns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SecretEnvPatterns")
            .field("all_names", &self.set.is_none())
            .finish_non_exhaustive()
    }
}
