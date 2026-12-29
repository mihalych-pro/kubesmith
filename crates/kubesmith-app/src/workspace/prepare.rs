//! Explicit local startup inputs and additive source preparation.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use kubesmith_core::cli::CommonArgs;
use kubesmith_core::discovery::{ScanOptions, Sources};
use kubesmith_core::settings::{Loaded, OverrideError, SearchEnv, SearchError};

use crate::host::load_settings;

/// Inputs supplied by a local host. No process environment is read.
#[derive(Clone, Default)]
pub struct LocalInputs {
    pub args: CommonArgs,
    pub home: Option<PathBuf>,
    pub kubeconfig_env: Option<OsString>,
}

impl fmt::Debug for LocalInputs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalInputs").finish_non_exhaustive()
    }
}

/// A startup failure with safe core reason types.
pub enum PreparationError {
    Overrides(OverrideError),
    Settings(SearchError),
}

impl fmt::Debug for PreparationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreparationError").finish_non_exhaustive()
    }
}

impl fmt::Display for PreparationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overrides(error) => fmt::Display::fmt(error, f),
            Self::Settings(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for PreparationError {}

/// Effective settings and ordered local source groups.
pub struct PreparedLocal {
    pub(super) settings: Loaded,
    pub(super) groups: Vec<Sources>,
    pub(super) options: ScanOptions,
}

impl fmt::Debug for PreparedLocal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreparedLocal")
            .field("groups", &self.groups.len())
            .finish_non_exhaustive()
    }
}

impl PreparedLocal {
    /// Load settings once from the explicit search inputs.
    pub fn load(env: &SearchEnv, inputs: LocalInputs) -> Result<Self, PreparationError> {
        let loaded = load_settings(&inputs.args, env)?;
        Ok(Self::from_loaded(loaded, inputs))
    }

    /// Use a host's settings load without reading it again.
    /// The load must include the same CommonArgs::overrides as `inputs`.
    pub fn from_loaded(settings: Loaded, inputs: LocalInputs) -> Self {
        let options = inputs.args.scan_options(&settings);
        let groups = inputs
            .args
            .source_groups(&settings, inputs.kubeconfig_env, inputs.home);
        Self {
            settings,
            groups,
            options,
        }
    }

    /// Ordered owner-worker inputs for discovery and later watch integration.
    pub fn source_groups(&self) -> &[Sources] {
        &self.groups
    }
    pub fn scan_options(&self) -> &ScanOptions {
        &self.options
    }
    pub fn settings(&self) -> &Loaded {
        &self.settings
    }
}
