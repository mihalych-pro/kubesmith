//! Shared process inputs and settings load for local hosts.

use std::ffi::OsString;

use kubesmith_core::cli::CommonArgs;
use kubesmith_core::settings::{self, Loaded, Platform, SearchEnv};

use crate::workspace::{LocalInputs, OwnerStart, PreparationError};

/// Settings search inputs and local startup arguments supplied by a host.
pub struct HostInputs {
    search: SearchEnv,
    local: LocalInputs,
}

impl HostInputs {
    /// Capture the process inputs once.
    pub fn from_process(args: CommonArgs) -> Self {
        let search = SearchEnv {
            config_env: std::env::var_os("KUBESMITH_CONFIG"),
            executable: std::env::current_exe().ok(),
            home: std::env::home_dir(),
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME"),
            xdg_config_dirs: std::env::var_os("XDG_CONFIG_DIRS"),
            appdata: std::env::var_os("APPDATA"),
            programdata: std::env::var_os("PROGRAMDATA"),
            system_folder: std::env::var_os("KUBESMITH_SYSTEM_CONFIG_DIR")
                .map(std::path::PathBuf::from)
                .or_else(|| SearchEnv::new(Platform::current()).system_folder),
            ..SearchEnv::new(Platform::current())
        };
        Self::new(args, search, std::env::var_os("KUBECONFIG"))
    }

    /// Take explicit inputs from the host.
    pub fn new(args: CommonArgs, search: SearchEnv, kubeconfig_env: Option<OsString>) -> Self {
        let local = LocalInputs {
            args,
            home: search.home.clone(),
            kubeconfig_env,
        };
        Self { search, local }
    }

    /// Load settings before starting the host.
    pub fn load(self) -> Result<LoadedHost, PreparationError> {
        let settings = load_settings(&self.local.args, &self.search)?;
        Ok(LoadedHost {
            settings,
            local: self.local,
        })
    }
}

/// Loaded settings and their corresponding local inputs.
pub struct LoadedHost {
    settings: Loaded,
    local: LocalInputs,
}

impl LoadedHost {
    pub fn settings(&self) -> &Loaded {
        &self.settings
    }

    /// Take the settings for a host without local discovery.
    pub fn into_settings(self) -> Loaded {
        self.settings
    }

    /// Select server folders on the browser owner without opening documents.
    pub fn into_browser_start(self) -> OwnerStart {
        OwnerStart::BrowserServer {
            settings: self.settings,
            inputs: self.local,
        }
    }

    /// Start local discovery with the settings already in memory.
    pub fn into_owner_start(self) -> OwnerStart {
        OwnerStart::LoadedLocal {
            settings: self.settings,
            inputs: self.local,
        }
    }
}

pub(crate) fn load_settings(
    args: &CommonArgs,
    search: &SearchEnv,
) -> Result<Loaded, PreparationError> {
    let overrides = args.overrides().map_err(PreparationError::Overrides)?;
    settings::load(search, overrides).map_err(PreparationError::Settings)
}
