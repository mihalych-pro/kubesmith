//! The start-up combination of the flags, the settings and the environment.

use std::ffi::OsString;
use std::path::PathBuf;

use super::{CliPath, CommonArgs};
use crate::discovery::{ScanOptions, Sources};
use crate::settings::{Key, Loaded, OverrideError, Overrides};

impl CommonArgs {
    /// Return the settings overrides of this run.
    ///
    /// `--config` is the explicit settings path. `--lang`, `--theme`,
    /// `--read-only` and `--max-depth` override `general.language`,
    /// `appearance.mode`, `files.read_only` and `files.max_depth`. The
    /// `--ignore` values follow the `files.ignore` list of the settings. A
    /// flag that is not given adds no override.
    ///
    /// # Errors
    ///
    /// Returns [`OverrideError`] when the depth is 0 or the ignore patterns
    /// are not valid. The parser refuses each such value, so only the
    /// `--ignore` patterns together can be too large to compile.
    pub fn overrides(&self) -> Result<Overrides, OverrideError> {
        let mut overrides = Overrides::default();
        if let Some(path) = &self.config {
            overrides = overrides.with_config(path);
        }
        if let Some(language) = self.lang {
            overrides = overrides.with_language(language);
        }
        if let Some(theme) = self.theme {
            overrides = overrides.with_theme(theme);
        }
        if self.read_only {
            overrides = overrides.with_read_only(true);
        }
        if let Some(depth) = self.max_depth {
            overrides = overrides.with_max_depth(depth)?;
        }
        if !self.ignore.is_empty() {
            overrides = overrides.with_extra_ignore(self.ignore.clone())?;
        }
        Ok(overrides)
    }

    /// Return the ordered kubeconfig source groups for a local workspace.
    ///
    /// 1. The default file and folder scan for the supplied `home`.
    /// 2. The effective `sources.files` and `sources.folders` of `loaded`.
    /// 3. The entries of a non-empty `kubeconfig_env`.
    /// 4. The explicit `--file` and `--dir` values and positional paths.
    ///
    /// The CLI file and folder lists each preserve argument order.
    /// An existing positional directory goes in the folder list. Other
    /// positional paths go in the file list.
    pub fn source_groups(
        &self,
        loaded: &Loaded,
        kubeconfig_env: Option<OsString>,
        home: Option<PathBuf>,
    ) -> Vec<Sources> {
        let mut explicit = Sources::default();
        for input in &self.paths.0 {
            match input {
                CliPath::File(path) => explicit.files.push(path.clone()),
                CliPath::Folder(path) => explicit.folders.push(path.clone()),
                CliPath::Positional(path) if path.is_dir() => explicit.folders.push(path.clone()),
                CliPath::Positional(path) => explicit.files.push(path.clone()),
            }
        }
        vec![
            Sources {
                home,
                ..Sources::default()
            },
            Sources {
                files: loaded.paths(Key::SourceFiles).value,
                folders: loaded.paths(Key::SourceFolders).value,
                ..Sources::default()
            },
            Sources {
                kubeconfig_env: kubeconfig_env.filter(|value| !value.is_empty()),
                ..Sources::default()
            },
            explicit,
        ]
    }

    /// Return the scan options of this run.
    ///
    /// `loaded` must come from a load with [`CommonArgs::overrides`], so its
    /// effective `files.max_depth` holds `--max-depth` and its effective
    /// `files.ignore` holds the `--ignore` values. `--recursive` without
    /// `--max-depth` removes the depth limit.
    pub fn scan_options(&self, loaded: &Loaded) -> ScanOptions {
        let mut options = loaded.scan_options();
        if self.recursive && self.max_depth.is_none() {
            options.max_depth = usize::MAX;
        }
        options
    }
}
