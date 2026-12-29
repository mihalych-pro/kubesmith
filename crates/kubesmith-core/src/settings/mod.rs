//! The settings file that the TUI, the GUI and the web mode share.
//!
//! The caller passes the environment in [`SearchEnv`] and the values of the
//! command line in [`Overrides`], so this module reads no environment
//! variable. A key takes the value of the strongest layer that has a valid
//! value: the overrides, the user file, the system files, the built-in
//! default. If the first layer that sets `secrets.env_patterns` has an
//! invalid list, the built-in policy masks all environment values.
//!
//! ```
//! use kubesmith_core::settings::{self, Origin, Overrides, Platform, SearchEnv, ThemeMode};
//!
//! let folder = tempfile::tempdir().unwrap();
//! let path = folder.path().join("settings.toml");
//! std::fs::write(&path, "[appearance]\nmode = \"dark\" # my choice\n").unwrap();
//! let overrides = Overrides::default().with_config(&path);
//! let env = SearchEnv {
//!     xdg_config_dirs: Some(folder.path().as_os_str().to_owned()),
//!     system_folder: None,
//!     ..SearchEnv::new(Platform::Unix)
//! };
//!
//! let loaded = settings::load(&env, overrides).unwrap();
//! assert_eq!(loaded.theme().value, ThemeMode::Dark);
//! assert_eq!(loaded.theme().origin, Origin::UserFile);
//! ```

mod draft;
mod keys;
mod load;
mod problem;
mod search;
mod secret_env_patterns;
mod tree;
mod types;
mod write;

#[cfg(test)]
mod draft_tests;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod test_support;

pub use draft::{Change, Draft, RECENT_LIMIT};
pub use keys::{Key, SecretString, Value, ValueProblem};
pub use load::{Effective, Loaded, Origin, SETTINGS_READ_LIMIT, SecretArgPatterns, load};
pub use problem::{Problem, ProblemKind, ProblemPlace, ReadFailure};
pub use search::{
    FileReport, FileState, Format, PlaceKind, PlaceReport, Platform, Search, SearchEnv,
    SearchError, SettingsFile, UNIX_SYSTEM_FOLDER, search,
};
pub use secret_env_patterns::SecretEnvPatterns;
pub use types::{
    ColorDepth, LanguageSetting, OverrideError, Overrides, ThemeMode, ThemeSchemeSource,
    UnknownColorDepth, UnknownLanguageSetting, UnknownThemeMode, UnknownThemeSchemeSource,
};
pub use write::SaveError;
