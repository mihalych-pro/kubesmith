//! The load of the settings: the layers, the overrides and the effective
//! value of each key with its origin.

use std::fmt;
use std::path::{Path, PathBuf};

use super::keys::{Key, SecretString, Value};
use super::problem::{Problem, ProblemKind, ProblemPlace, ReadFailure};
use super::search::{
    FileState, Format, PlaceKind, Platform, Search, SearchEnv, SearchError, SettingsFile, search,
};
use super::secret_env_patterns::SecretEnvPatterns;
use super::tree::{Editable, Layer, parse, read_layer};
use super::types::{ColorDepth, LanguageSetting, Overrides, ThemeMode, ThemeSchemeSource};
use crate::discovery::{NamePatterns, ScanOptions};
use crate::files::{self, ReadError, ReadLimit, Snapshot};

/// The largest settings file in bytes: 1 MiB.
pub const SETTINGS_READ_LIMIT: u64 = 1024 * 1024;

/// Where an effective value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// The command line or the environment, for this run only.
    Override,
    /// The user file.
    UserFile,
    /// The system file at this path.
    SystemFile(PathBuf),
    /// The built-in default.
    BuiltIn,
}

/// An effective value with its origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective<T> {
    /// The value.
    pub value: T,
    /// Where the value comes from.
    pub origin: Origin,
}

impl<T> Effective<T> {
    /// Return true when the value is overridden for this run.
    pub fn is_overridden(&self) -> bool {
        self.origin == Origin::Override
    }

    /// Apply `change` to the value and keep the origin.
    fn map<U>(self, change: impl FnOnce(T) -> U) -> Effective<U> {
        Effective {
            value: change(self.value),
            origin: self.origin,
        }
    }
}

/// The effective value of `secrets.arg_patterns`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretArgPatterns {
    /// No layer sets the key: use the built-in list of the secret rules.
    BuiltIn,
    /// The list of a settings file.
    User(Vec<String>),
}

/// The state of the user file at the load.
#[derive(Clone)]
pub(super) enum UserState {
    /// No file is on disk. A save creates it.
    Missing,
    /// The file was read and parsed.
    Read {
        text: String,
        snapshot: Option<Snapshot>,
        editable: Box<Editable>,
    },
    /// The file cannot be read or parsed. A save is refused.
    Broken,
}

/// One system file.
#[derive(Debug, Clone)]
struct SystemLayer {
    path: PathBuf,
    layer: Layer,
}

/// The loaded settings: the user file, the system files, the overrides and
/// the problems.
///
/// `Debug` shows no text of a file.
#[derive(Clone)]
pub struct Loaded {
    env: SearchEnv,
    overrides: Overrides,
    search: Search,
    target: Option<SettingsFile>,
    pub(super) user_state: UserState,
    pub(super) user: Layer,
    system: Vec<SystemLayer>,
    problems: Vec<Problem>,
}

/// Load the settings for `env` and `overrides`.
///
/// A file that cannot be read or has a wrong value adds a problem and does
/// not stop the load.
///
/// # Errors
///
/// Returns [`SearchError`] when the explicit settings path is not usable.
pub fn load(env: &SearchEnv, overrides: Overrides) -> Result<Loaded, SearchError> {
    let search = search(env, &overrides)?;
    let mut problems = Vec::new();
    let target = search.user.clone().or_else(|| {
        search.new_file.clone().map(|path| SettingsFile {
            path,
            format: Format::Toml,
            place: PlaceKind::ConfigHome,
        })
    });
    let (user_state, user) = match &search.user {
        Some(file) => read_user(file, &mut problems),
        None => (UserState::Missing, Layer::default()),
    };
    let system = search
        .system
        .iter()
        .filter_map(|file| read_system(file, &mut problems))
        .collect();
    Ok(Loaded {
        env: env.clone(),
        overrides,
        search,
        target,
        user_state,
        user,
        system,
        problems,
    })
}

/// Read and parse the user file.
fn read_user(file: &SettingsFile, problems: &mut Vec<Problem>) -> (UserState, Layer) {
    match files::read(&file.path, ReadLimit::new(SETTINGS_READ_LIMIT)) {
        Ok((text, snapshot)) => user_from_text(file, text, Some(snapshot), problems),
        Err(ReadError::NotFound { .. }) => (UserState::Missing, Layer::default()),
        Err(error) => {
            problems.push(read_problem(&file.path, &error));
            (UserState::Broken, Layer::default())
        }
    }
}

/// Parse the text of the user file.
fn user_from_text(
    file: &SettingsFile,
    text: String,
    snapshot: Option<Snapshot>,
    problems: &mut Vec<Problem>,
) -> (UserState, Layer) {
    match parse(file.format, &text, &file.path) {
        Ok((editable, tree)) => {
            let before = problems.len();
            let layer = read_layer(&tree, &file.path, problems);
            if problems[before..]
                .iter()
                .any(|problem| problem.kind.blocks_save())
            {
                return (UserState::Broken, Layer::default());
            }
            let state = UserState::Read {
                text,
                snapshot,
                editable: Box::new(editable),
            };
            (state, layer)
        }
        Err(problem) => {
            problems.push(problem);
            (UserState::Broken, Layer::default())
        }
    }
}

/// Read and parse one system file. A missing file gives `None` quietly.
fn read_system(file: &SettingsFile, problems: &mut Vec<Problem>) -> Option<SystemLayer> {
    let text = match files::read(&file.path, ReadLimit::new(SETTINGS_READ_LIMIT)) {
        Ok((text, _)) => text,
        Err(ReadError::NotFound { .. }) => return None,
        Err(error) => {
            problems.push(read_problem(&file.path, &error));
            return None;
        }
    };
    match parse(file.format, &text, &file.path) {
        Ok((_, tree)) => Some(SystemLayer {
            path: file.path.clone(),
            layer: read_layer(&tree, &file.path, problems),
        }),
        Err(problem) => {
            problems.push(problem);
            None
        }
    }
}

/// Return the problem of a read error of `path`.
fn read_problem(path: &Path, error: &ReadError) -> Problem {
    Problem {
        file: path.to_path_buf(),
        place: ProblemPlace::File,
        kind: ProblemKind::Read(ReadFailure::from(error)),
    }
}

impl Loaded {
    /// Read the browser settings from memory. No path is resolved on the host.
    pub fn in_memory(text: String) -> Result<Self, super::SaveError> {
        if text.len() as u64 > SETTINGS_READ_LIMIT {
            return Err(super::SaveError::InvalidResult);
        }
        let target = SettingsFile {
            path: "settings.toml".into(),
            format: Format::Toml,
            place: PlaceKind::ConfigHome,
        };
        let mut problems = Vec::new();
        let (user_state, user) = user_from_text(&target, text, None, &mut problems);
        if !problems.is_empty()
            || matches!(user_state, UserState::Broken)
            || user.values.contains_key(&Key::WebPassword)
        {
            return Err(super::SaveError::InvalidResult);
        }
        Ok(Self {
            env: SearchEnv::new(Platform::Unix),
            overrides: Overrides::default(),
            search: Search {
                user: Some(target.clone()),
                system: vec![],
                new_file: None,
                places: vec![],
            },
            target: Some(target),
            user_state,
            user,
            system: vec![],
            problems,
        })
    }

    pub(super) fn is_in_memory(&self) -> bool {
        matches!(self.user_state, UserState::Read { snapshot: None, .. })
    }

    /// Load the settings again with the same environment and overrides.
    ///
    /// # Errors
    ///
    /// Returns [`SearchError`] when the explicit settings path is not usable.
    pub fn reload(&self) -> Result<Loaded, SearchError> {
        if self.is_in_memory() {
            return Ok(self.clone());
        }
        load(&self.env, self.overrides.clone())
    }

    /// Return the result of the search.
    pub fn search(&self) -> &Search {
        &self.search
    }

    /// Return the overrides of this run.
    pub fn overrides(&self) -> &Overrides {
        &self.overrides
    }

    /// Return the problems of all files.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// Return the file that a save writes: the user file, or the place of a
    /// new file. `None` means that no settings place is known.
    pub fn save_target(&self) -> Option<&SettingsFile> {
        self.target.as_ref()
    }

    /// Return true when a save can write the user file: the file is missing
    /// or was read without a read or syntax problem, and a place is known.
    pub fn can_save(&self) -> bool {
        self.target.is_some() && !matches!(self.user_state, UserState::Broken)
    }

    /// Return the effective value of `key` with its origin. `None` is the
    /// built-in policy of a secret pattern key.
    pub fn value(&self, key: Key) -> Effective<Option<Value>> {
        match self.override_value(key) {
            Some(value) => Effective {
                value: Some(value),
                origin: Origin::Override,
            },
            None => self.stored(key),
        }
    }

    /// Return the value of `key` without overrides: the user file, then the
    /// system files, then the built-in default.
    pub fn stored(&self, key: Key) -> Effective<Option<Value>> {
        if let Some(value) = self.user.values.get(&key) {
            return Effective {
                value: Some(value.clone()),
                origin: Origin::UserFile,
            };
        }
        if key == Key::SecretEnvPatterns && self.user.invalid.contains(&key) {
            return built_in(key);
        }
        self.below_user(key)
    }

    /// Return the value of `key` from the layers under the user file.
    pub(super) fn below_user(&self, key: Key) -> Effective<Option<Value>> {
        for system in &self.system {
            if let Some(value) = system.layer.values.get(&key) {
                return Effective {
                    value: Some(value.clone()),
                    origin: Origin::SystemFile(system.path.clone()),
                };
            }
            if key == Key::SecretEnvPatterns && system.layer.invalid.contains(&key) {
                return built_in(key);
            }
        }
        built_in(key)
    }

    /// Return true when an override sets `key` for this run.
    pub fn is_overridden(&self, key: Key) -> bool {
        self.override_value(key).is_some()
    }

    /// Return the value of the overrides for `key`.
    fn override_value(&self, key: Key) -> Option<Value> {
        let overrides = &self.overrides;
        match key {
            Key::Language => overrides
                .language()
                .map(|language| Value::Language(LanguageSetting::Fixed(language))),
            Key::ThemeMode => overrides.theme().map(Value::Theme),
            Key::DarkScheme => overrides
                .dark_scheme()
                .map(|value| Value::Scheme(value.to_owned())),
            Key::LightScheme => overrides
                .light_scheme()
                .map(|value| Value::Scheme(value.to_owned())),
            Key::TuiSchemeSource => overrides.tui_scheme_source().map(Value::SchemeSource),
            Key::TuiScheme => overrides
                .tui_scheme()
                .map(|value| Value::Scheme(value.to_owned())),
            Key::TuiColorDepth => overrides.color_depth().map(Value::ColorDepth),
            Key::ReadOnly => overrides.read_only().map(Value::Bool),
            Key::MaxDepth => overrides.max_depth().map(Value::Count),
            Key::Ignore if !overrides.extra_ignore().is_empty() => {
                let mut list = list_of(self.stored(key).value);
                list.extend(overrides.extra_ignore().iter().cloned());
                Some(Value::List(list))
            }
            _ => None,
        }
    }

    /// Return the effective language.
    pub fn language(&self) -> Effective<LanguageSetting> {
        self.value(Key::Language).map(|value| match value {
            Some(Value::Language(language)) => language,
            _ => LanguageSetting::System,
        })
    }

    /// Return the effective theme mode.
    pub fn theme(&self) -> Effective<ThemeMode> {
        self.value(Key::ThemeMode).map(|value| match value {
            Some(Value::Theme(mode)) => mode,
            _ => ThemeMode::System,
        })
    }

    pub fn dark_scheme(&self) -> Effective<String> {
        self.value(Key::DarkScheme).map(|value| match value {
            Some(Value::Scheme(id)) => id,
            _ => "kubesmith-dark".to_owned(),
        })
    }

    pub fn light_scheme(&self) -> Effective<String> {
        self.value(Key::LightScheme).map(|value| match value {
            Some(Value::Scheme(id)) => id,
            _ => "kubesmith-light".to_owned(),
        })
    }

    pub fn tui_scheme_source(&self) -> Effective<ThemeSchemeSource> {
        self.value(Key::TuiSchemeSource).map(|value| match value {
            Some(Value::SchemeSource(source)) => source,
            _ => ThemeSchemeSource::Terminal,
        })
    }

    pub fn tui_scheme(&self) -> Effective<String> {
        self.value(Key::TuiScheme).map(|value| match value {
            Some(Value::Scheme(id)) => id,
            _ => "kubesmith-dark".to_owned(),
        })
    }

    pub fn color_depth(&self) -> Effective<ColorDepth> {
        self.value(Key::TuiColorDepth).map(|value| match value {
            Some(Value::ColorDepth(depth)) => depth,
            _ => ColorDepth::Auto,
        })
    }

    /// Return the effective scan depth.
    pub fn max_depth(&self) -> Effective<usize> {
        self.value(Key::MaxDepth).map(|value| match value {
            Some(Value::Count(depth)) => depth,
            _ => crate::discovery::DEFAULT_MAX_DEPTH,
        })
    }

    /// Return the effective value of a boolean key. A key of another type
    /// gives false.
    pub fn flag(&self, key: Key) -> Effective<bool> {
        self.value(key)
            .map(|value| matches!(value, Some(Value::Bool(true))))
    }

    /// Return the effective list of a list key as it is written. A key of
    /// another type gives an empty list.
    pub fn list(&self, key: Key) -> Effective<Vec<String>> {
        self.value(key).map(list_of)
    }

    /// Return the effective list of a path key. A leading `~/` (and `~\` on
    /// Windows) becomes the home folder.
    pub fn paths(&self, key: Key) -> Effective<Vec<PathBuf>> {
        let home = self.env.home();
        let platform = self.env.platform;
        self.list(key).map(|list| {
            list.iter()
                .map(|path| expand_home(path, home, platform))
                .collect()
        })
    }

    /// Return the effective value of `secrets.arg_patterns`.
    pub fn secret_arg_patterns(&self) -> Effective<SecretArgPatterns> {
        self.value(Key::SecretArgPatterns).map(|value| match value {
            Some(Value::List(list)) => SecretArgPatterns::User(list),
            _ => SecretArgPatterns::BuiltIn,
        })
    }

    /// Return the matcher of the effective `secrets.env_patterns`.
    pub fn secret_env_patterns(&self) -> Effective<SecretEnvPatterns> {
        self.value(Key::SecretEnvPatterns).map(|value| match value {
            Some(Value::List(list)) => SecretEnvPatterns::new(&list).unwrap_or_default(),
            _ => SecretEnvPatterns::default(),
        })
    }

    /// Return the configured web password, when it is non-empty.
    pub fn web_password(&self) -> Effective<Option<SecretString>> {
        self.value(Key::WebPassword).map(|value| match value {
            Some(Value::Secret(password)) if !password.expose().is_empty() => Some(password),
            _ => None,
        })
    }

    /// Return the scan options of the effective `files.max_depth`,
    /// `files.backup_patterns` and `files.ignore`.
    pub fn scan_options(&self) -> ScanOptions {
        let backup = self.list(Key::BackupPatterns).value;
        let ignore = self.list(Key::Ignore).value;
        ScanOptions {
            max_depth: self.max_depth().value,
            backup_patterns: NamePatterns::new(&backup).unwrap_or_default(),
            ignore_patterns: NamePatterns::new(&ignore).unwrap_or_default(),
            ..ScanOptions::default()
        }
    }

    /// Return the text of the user file as the load read it, for the old
    /// side of a file diff. `None` means that the file is missing or has a
    /// read or syntax problem.
    pub fn user_text(&self) -> Option<&str> {
        match &self.user_state {
            UserState::Read { text, .. } => Some(text),
            _ => None,
        }
    }

    /// Return the loaded text and snapshot of the user file, when it was read.
    pub(super) fn last_known(&self) -> Option<(&str, &Snapshot)> {
        match &self.user_state {
            UserState::Read {
                text,
                snapshot: Some(snapshot),
                ..
            } => Some((text, snapshot)),
            _ => None,
        }
    }

    /// Return a load with the user file replaced by `text`, which a save
    /// wrote to the save target with the result `snapshot`.
    pub(super) fn after_write(&self, text: String, snapshot: Snapshot) -> Loaded {
        let mut loaded = self.clone();
        let Some(target) = self.target.clone() else {
            return loaded;
        };
        let mut problems: Vec<Problem> = self
            .problems
            .iter()
            .filter(|problem| problem.file != target.path)
            .cloned()
            .collect();
        let (state, layer) = user_from_text(&target, text, Some(snapshot), &mut problems);
        if loaded.search.user.is_none() {
            for file in loaded
                .search
                .places
                .iter_mut()
                .flat_map(|place| place.files.iter_mut())
                .filter(|file| file.path == target.path)
            {
                file.state = FileState::Used;
            }
            loaded.search.user = Some(target);
            loaded.search.new_file = None;
        }
        loaded.user_state = state;
        loaded.user = layer;
        loaded.problems = problems;
        loaded
    }
}

impl fmt::Debug for Loaded {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = match &self.user_state {
            UserState::Missing => "missing",
            UserState::Read { .. } => "read",
            UserState::Broken => "broken",
        };
        formatter
            .debug_struct("Loaded")
            .field("target", &self.target)
            .field("user_state", &state)
            .field("user_keys", &self.user.values.keys().collect::<Vec<_>>())
            .field(
                "system_files",
                &self
                    .system
                    .iter()
                    .map(|layer| &layer.path)
                    .collect::<Vec<_>>(),
            )
            .field("problems", &self.problems.len())
            .finish_non_exhaustive()
    }
}

/// Return the built-in policy of `key`.
fn built_in(key: Key) -> Effective<Option<Value>> {
    Effective {
        value: key.default_value(),
        origin: Origin::BuiltIn,
    }
}

/// Return the list of `value`, or an empty list for another value.
fn list_of(value: Option<Value>) -> Vec<String> {
    match value {
        Some(Value::List(list)) => list,
        _ => Vec::new(),
    }
}

/// Return `path` with a leading `~/` replaced by `home`. On Windows `~\`
/// works too. Without a home the path stays as written.
fn expand_home(path: &str, home: Option<&Path>, platform: Platform) -> PathBuf {
    let rest = path.strip_prefix("~/").or_else(|| match platform {
        Platform::Windows => path.strip_prefix("~\\"),
        Platform::Unix => None,
    });
    match (rest, home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}
