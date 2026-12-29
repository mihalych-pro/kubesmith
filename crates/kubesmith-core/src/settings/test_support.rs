//! Helpers of the unit tests of the settings. The environments keep every
//! folder inside a temporary folder, so no test reads the real home.

use std::path::Path;

use super::search::{Platform, SearchEnv};

/// Write `text` to `path` and create the parent folders.
pub(super) fn write_file(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Return a Unix environment with all folders inside `root`: the executable
/// in `bin`, the home in `home`, `XDG_CONFIG_DIRS` as `xdg-dirs` and the
/// system folder `etc-kubesmith`.
pub(super) fn unix_env(root: &Path) -> SearchEnv {
    SearchEnv {
        executable: Some(root.join("bin").join("kubesmith")),
        home: Some(root.join("home")),
        xdg_config_dirs: Some(root.join("xdg-dirs").into_os_string()),
        system_folder: Some(root.join("etc-kubesmith")),
        ..SearchEnv::new(Platform::Unix)
    }
}

/// Return a Windows environment with all folders inside `root`: the
/// executable in `bin`, the home in `profile`, `APPDATA` as `roaming` and
/// `PROGRAMDATA` as `programdata`.
pub(super) fn windows_env(root: &Path) -> SearchEnv {
    SearchEnv {
        executable: Some(root.join("bin").join("kubesmith.exe")),
        home: Some(root.join("profile")),
        appdata: Some(root.join("roaming").into_os_string()),
        programdata: Some(root.join("programdata").into_os_string()),
        ..SearchEnv::new(Platform::Windows)
    }
}
