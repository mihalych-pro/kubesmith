//! The search for the user settings file and the system settings files.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use super::types::Overrides;

/// The rule set of the folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Linux, macOS and other Unix systems: XDG folders and `/etc`.
    Unix,
    /// Windows: `%APPDATA%`, the home folder and `%PROGRAMDATA%`.
    Windows,
}

impl Platform {
    /// Return the rule set of the platform of this build.
    pub fn current() -> Self {
        if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Unix
        }
    }
}

/// The fixed system folder of the settings on Unix.
pub const UNIX_SYSTEM_FOLDER: &str = "/etc/kubesmith";

/// The default of `XDG_CONFIG_DIRS`.
const DEFAULT_XDG_CONFIG_DIRS: &str = "/etc/xdg";

/// The environment of the search. The caller fills it, so the search reads
/// no environment variable. An empty value counts as not set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchEnv {
    /// The rule set of the folders.
    pub platform: Platform,
    /// The value of `KUBESMITH_CONFIG`.
    pub config_env: Option<OsString>,
    /// The path of the running executable.
    pub executable: Option<PathBuf>,
    /// The home folder of the user.
    pub home: Option<PathBuf>,
    /// The value of `XDG_CONFIG_HOME`. Windows does not use it.
    pub xdg_config_home: Option<OsString>,
    /// The value of `XDG_CONFIG_DIRS`. Windows does not use it.
    pub xdg_config_dirs: Option<OsString>,
    /// The value of `APPDATA`. Only Windows uses it.
    pub appdata: Option<OsString>,
    /// The value of `PROGRAMDATA`. Only Windows uses it.
    pub programdata: Option<OsString>,
    /// The fixed system folder after the XDG folders. Only Unix uses it.
    pub system_folder: Option<PathBuf>,
}

impl SearchEnv {
    /// Return an environment with no values set for `platform`. On Unix the
    /// system folder is [`UNIX_SYSTEM_FOLDER`].
    pub fn new(platform: Platform) -> Self {
        Self {
            platform,
            config_env: None,
            executable: None,
            home: None,
            xdg_config_home: None,
            xdg_config_dirs: None,
            appdata: None,
            programdata: None,
            system_folder: match platform {
                Platform::Unix => Some(PathBuf::from(UNIX_SYSTEM_FOLDER)),
                Platform::Windows => None,
            },
        }
    }

    /// Return the home folder, or `None` when it is not set or empty.
    pub(super) fn home(&self) -> Option<&Path> {
        self.home
            .as_deref()
            .filter(|home| !home.as_os_str().is_empty())
    }
}

/// The format of a settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// TOML, extension `.toml`.
    Toml,
    /// YAML, extension `.yaml` or `.yml`.
    Yaml,
}

impl Format {
    /// Return the format of `path` from its extension. The comparison
    /// ignores ASCII case.
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        EXTENSIONS
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(extension))
            .map(|(_, format)| format)
    }
}

/// The accepted extensions in the order of the search inside one place.
const EXTENSIONS: [(&str, Format); 3] = [
    ("toml", Format::Toml),
    ("yaml", Format::Yaml),
    ("yml", Format::Yaml),
];

/// A place of the search order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    /// The path of `--config`.
    ConfigFlag,
    /// The path of `$KUBESMITH_CONFIG`.
    ConfigEnv,
    /// `kubesmith.*` next to the executable.
    Portable,
    /// `$XDG_CONFIG_HOME/kubesmith/config.*`, `~/.config/kubesmith/config.*`,
    /// or `%APPDATA%\kubesmith\config.*` on Windows.
    ConfigHome,
    /// `~/.kubesmith.*`.
    Home,
    /// A read-only system file.
    System,
}

/// The state of one file of the search report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    /// The file is used.
    Used,
    /// The file exists, but an earlier file of the same place is used.
    Ignored,
    /// The file does not exist.
    NotFound,
    /// The file is not looked at, because an earlier place won.
    NotUsed,
}

/// One file of the search report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReport {
    /// The path of the file.
    pub path: PathBuf,
    /// The state of the file.
    pub state: FileState,
}

/// One place of the search report with its files in the order of the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceReport {
    /// The place.
    pub kind: PlaceKind,
    /// The files of the place.
    pub files: Vec<FileReport>,
}

/// A settings file that the search selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsFile {
    /// The path of the file. A user file at an explicit path can be missing.
    pub path: PathBuf,
    /// The format of the file.
    pub format: Format,
    /// The place of the file.
    pub place: PlaceKind,
}

/// The result of the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    /// The user file, or `None` when no place has a file.
    pub user: Option<SettingsFile>,
    /// The system files, the strongest first.
    pub system: Vec<SettingsFile>,
    /// The path where a save creates the user file when `user` is `None`.
    pub new_file: Option<PathBuf>,
    /// Every place of the user search order, then the system places.
    pub places: Vec<PlaceReport>,
}

/// An error of the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    /// The explicit path has an extension other than `.toml`, `.yaml` or `.yml`.
    UnsupportedExtension {
        /// The explicit path.
        path: PathBuf,
    },
    /// The explicit path is a folder.
    IsDirectory {
        /// The explicit path.
        path: PathBuf,
    },
}

impl fmt::Display for SearchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedExtension { path } => write!(
                formatter,
                "settings file {} has an unsupported extension, expected .toml, .yaml or .yml",
                path.display()
            ),
            Self::IsDirectory { path } => {
                write!(formatter, "settings path {} is a folder", path.display())
            }
        }
    }
}

impl std::error::Error for SearchError {}

/// A place with the files to look for, in the order of the search.
struct Candidates {
    kind: PlaceKind,
    files: Vec<(PathBuf, Format)>,
}

/// Find the user file and the system files.
///
/// An explicit path (`--config`, then `$KUBESMITH_CONFIG`) is the user file
/// whether it exists or not. Otherwise the first place with a file wins.
/// Inside one place the first existing file of `.toml`, `.yaml`, `.yml` is
/// used and the others are reported as ignored. A file that exists but
/// cannot be read is still used, so the read reports the problem.
///
/// # Errors
///
/// Returns [`SearchError`] when the explicit path has an unsupported
/// extension or is a folder.
pub fn search(env: &SearchEnv, overrides: &Overrides) -> Result<Search, SearchError> {
    let mut places = Vec::new();
    let mut user = None;
    for candidates in user_places(env, overrides)? {
        if user.is_some() {
            places.push(report_not_used(&candidates));
            continue;
        }
        let explicit = matches!(
            candidates.kind,
            PlaceKind::ConfigFlag | PlaceKind::ConfigEnv
        );
        let (report, found) = if explicit {
            report_explicit(&candidates)
        } else {
            report_existing(&candidates)
        };
        places.push(report);
        user = found;
    }
    let new_file = match user {
        Some(_) => None,
        None => config_home(env).map(|folder| folder.join("config.toml")),
    };
    let mut system = Vec::new();
    for candidates in system_places(env) {
        let (report, found) = report_existing(&candidates);
        places.push(report);
        system.extend(found);
    }
    Ok(Search {
        user,
        system,
        new_file,
        places,
    })
}

/// Return the places of the user file in the order of the search.
fn user_places(env: &SearchEnv, overrides: &Overrides) -> Result<Vec<Candidates>, SearchError> {
    let mut places = Vec::new();
    let env_path = non_empty(env.config_env.as_deref()).map(Path::new);
    match (overrides.config(), env_path) {
        (Some(flag_path), env_path) => {
            places.push(explicit_place(PlaceKind::ConfigFlag, flag_path)?);
            // The flag wins, so the search does not check the environment path.
            if let Some(path) = env_path {
                let format = Format::from_path(path).unwrap_or(Format::Toml);
                places.push(Candidates {
                    kind: PlaceKind::ConfigEnv,
                    files: vec![(path.to_path_buf(), format)],
                });
            }
        }
        (None, Some(path)) => places.push(explicit_place(PlaceKind::ConfigEnv, path)?),
        (None, None) => {}
    }
    if let Some(folder) = env.executable.as_deref().and_then(Path::parent) {
        places.push(named_place(PlaceKind::Portable, folder, "kubesmith"));
    }
    if let Some(folder) = config_home(env) {
        places.push(named_place(PlaceKind::ConfigHome, &folder, "config"));
    }
    if let Some(home) = env.home() {
        places.push(named_place(PlaceKind::Home, home, ".kubesmith"));
    }
    Ok(places)
}

/// Return the places of the system files, the strongest first.
fn system_places(env: &SearchEnv) -> Vec<Candidates> {
    let mut folders = Vec::new();
    match env.platform {
        Platform::Unix => {
            let dirs = non_empty(env.xdg_config_dirs.as_deref())
                .unwrap_or(OsStr::new(DEFAULT_XDG_CONFIG_DIRS));
            folders.extend(
                std::env::split_paths(dirs)
                    .filter(|dir| dir.is_absolute())
                    .map(|dir| dir.join("kubesmith")),
            );
            folders.extend(env.system_folder.clone());
        }
        Platform::Windows => {
            if let Some(programdata) = non_empty(env.programdata.as_deref()) {
                folders.push(Path::new(programdata).join("kubesmith"));
            }
        }
    }
    folders
        .iter()
        .map(|folder| named_place(PlaceKind::System, folder, "config"))
        .collect()
}

/// Return the folder of the place [`PlaceKind::ConfigHome`].
fn config_home(env: &SearchEnv) -> Option<PathBuf> {
    match env.platform {
        Platform::Unix => {
            let xdg = non_empty(env.xdg_config_home.as_deref())
                .map(Path::new)
                .filter(|path| path.is_absolute());
            match xdg {
                Some(path) => Some(path.join("kubesmith")),
                None => env
                    .home()
                    .map(|home| home.join(".config").join("kubesmith")),
            }
        }
        Platform::Windows => {
            non_empty(env.appdata.as_deref()).map(|appdata| Path::new(appdata).join("kubesmith"))
        }
    }
}

/// Return the place of an explicit path with its format.
fn explicit_place(kind: PlaceKind, path: &Path) -> Result<Candidates, SearchError> {
    if std::fs::metadata(path).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(SearchError::IsDirectory {
            path: path.to_path_buf(),
        });
    }
    let format = Format::from_path(path).ok_or_else(|| SearchError::UnsupportedExtension {
        path: path.to_path_buf(),
    })?;
    Ok(Candidates {
        kind,
        files: vec![(path.to_path_buf(), format)],
    })
}

/// Return the place with the files `<folder>/<base>.toml`, `.yaml` and `.yml`.
fn named_place(kind: PlaceKind, folder: &Path, base: &str) -> Candidates {
    let files = EXTENSIONS
        .into_iter()
        .map(|(extension, format)| (folder.join(format!("{base}.{extension}")), format))
        .collect();
    Candidates { kind, files }
}

/// Report an explicit place. Its file is used whether it exists or not.
fn report_explicit(candidates: &Candidates) -> (PlaceReport, Option<SettingsFile>) {
    let (path, format) = &candidates.files[0];
    let report = PlaceReport {
        kind: candidates.kind,
        files: vec![FileReport {
            path: path.clone(),
            state: FileState::Used,
        }],
    };
    let found = SettingsFile {
        path: path.clone(),
        format: *format,
        place: candidates.kind,
    };
    (report, Some(found))
}

/// Report a place where the first existing file is used.
fn report_existing(candidates: &Candidates) -> (PlaceReport, Option<SettingsFile>) {
    let mut found = None;
    let files = candidates
        .files
        .iter()
        .map(|(path, format)| {
            let state = match (exists(path), &found) {
                (false, _) => FileState::NotFound,
                (true, Some(_)) => FileState::Ignored,
                (true, None) => {
                    found = Some(SettingsFile {
                        path: path.clone(),
                        format: *format,
                        place: candidates.kind,
                    });
                    FileState::Used
                }
            };
            FileReport {
                path: path.clone(),
                state,
            }
        })
        .collect();
    let report = PlaceReport {
        kind: candidates.kind,
        files,
    };
    (report, found)
}

/// Report a place after the winning place.
fn report_not_used(candidates: &Candidates) -> PlaceReport {
    PlaceReport {
        kind: candidates.kind,
        files: candidates
            .files
            .iter()
            .map(|(path, _)| FileReport {
                path: path.clone(),
                state: FileState::NotUsed,
            })
            .collect(),
    }
}

/// Return true when something is at `path`. An error other than "not
/// found" counts as a file, so the read reports the problem.
fn exists(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(_) => true,
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

/// Return `value` when it is set and not empty.
fn non_empty(value: Option<&OsStr>) -> Option<&OsStr> {
    value.filter(|value| !value.is_empty())
}
