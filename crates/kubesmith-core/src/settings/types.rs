//! Shared value types of the settings: the theme mode, the language choice
//! and the overrides of one run.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::discovery::{NamePatterns, PatternError};
use crate::schema::Language;
use crate::theme::find_scheme;

/// The color mode of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// Follow the mode of the operating system.
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl ThemeMode {
    /// All modes, in the order of the settings screen.
    pub const ALL: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];

    /// Return the word of the mode, for example `dark`.
    pub fn word(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }
}

impl fmt::Display for ThemeMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.word())
    }
}

/// The error for a word that is not a theme mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownThemeMode(pub String);

impl fmt::Display for UnknownThemeMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "unknown theme mode {:?}, expected one of system, light, dark",
            self.0
        )
    }
}

impl std::error::Error for UnknownThemeMode {}

impl FromStr for ThemeMode {
    type Err = UnknownThemeMode;

    /// Parse `system`, `light` or `dark`. The comparison ignores ASCII case.
    fn from_str(word: &str) -> Result<Self, Self::Err> {
        ThemeMode::ALL
            .into_iter()
            .find(|mode| mode.word().eq_ignore_ascii_case(word))
            .ok_or_else(|| UnknownThemeMode(word.to_owned()))
    }
}

/// The source of the terminal UI palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeSchemeSource {
    Terminal,
    App,
    Builtin,
}

impl ThemeSchemeSource {
    pub const ALL: [Self; 3] = [Self::Terminal, Self::App, Self::Builtin];
    pub const fn word(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::App => "app",
            Self::Builtin => "builtin",
        }
    }
}

impl fmt::Display for ThemeSchemeSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownThemeSchemeSource(pub String);
impl fmt::Display for UnknownThemeSchemeSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown TUI scheme source {:?}, expected one of terminal, app, builtin",
            self.0
        )
    }
}
impl std::error::Error for UnknownThemeSchemeSource {}
impl FromStr for ThemeSchemeSource {
    type Err = UnknownThemeSchemeSource;
    fn from_str(word: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|source| source.word().eq_ignore_ascii_case(word))
            .ok_or_else(|| UnknownThemeSchemeSource(word.to_owned()))
    }
}

/// The terminal color depth used by the TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorDepth {
    Auto,
    Truecolor,
    Colors256,
    Colors16,
}
impl ColorDepth {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Truecolor, Self::Colors256, Self::Colors16];
    pub const fn word(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Truecolor => "truecolor",
            Self::Colors256 => "256",
            Self::Colors16 => "16",
        }
    }
}
impl fmt::Display for ColorDepth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownColorDepth(pub String);
impl fmt::Display for UnknownColorDepth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown color depth {:?}, expected one of auto, truecolor, 256, 16",
            self.0
        )
    }
}
impl std::error::Error for UnknownColorDepth {}
impl FromStr for ColorDepth {
    type Err = UnknownColorDepth;
    fn from_str(word: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|depth| depth.word().eq_ignore_ascii_case(word))
            .ok_or_else(|| UnknownColorDepth(word.to_owned()))
    }
}

/// The language of the interface: the language of the system or a fixed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LanguageSetting {
    /// Follow the language of the operating system.
    System,
    /// Always this language.
    Fixed(Language),
}

impl fmt::Display for LanguageSetting {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LanguageSetting::System => formatter.write_str("system"),
            LanguageSetting::Fixed(language) => formatter.write_str(language.code()),
        }
    }
}

/// The error for a word that is not `system` and not a language code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownLanguageSetting(pub String);

impl fmt::Display for UnknownLanguageSetting {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "unknown language {:?}, expected one of system, en, ru, es, de, zh",
            self.0
        )
    }
}

impl std::error::Error for UnknownLanguageSetting {}

impl FromStr for LanguageSetting {
    type Err = UnknownLanguageSetting;

    /// Parse `system` or a language code. The comparison ignores ASCII case.
    fn from_str(word: &str) -> Result<Self, Self::Err> {
        if word.eq_ignore_ascii_case("system") {
            return Ok(LanguageSetting::System);
        }
        word.parse::<Language>()
            .map(LanguageSetting::Fixed)
            .map_err(|_| UnknownLanguageSetting(word.to_owned()))
    }
}

/// Values of the command line or the environment for one run.
///
/// These values win over every settings file and are never written to a
/// file. The `with_*` functions check each value, so an instance never holds
/// an invalid value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    config: Option<PathBuf>,
    language: Option<Language>,
    theme: Option<ThemeMode>,
    dark_scheme: Option<String>,
    light_scheme: Option<String>,
    tui_scheme_source: Option<ThemeSchemeSource>,
    tui_scheme: Option<String>,
    color_depth: Option<ColorDepth>,
    read_only: Option<bool>,
    max_depth: Option<usize>,
    extra_ignore: Vec<String>,
}

impl Overrides {
    /// Use the settings file at `path` (`--config`).
    #[must_use]
    pub fn with_config(mut self, path: impl Into<PathBuf>) -> Self {
        self.config = Some(path.into());
        self
    }

    /// Use `language` for this run (`--lang`).
    #[must_use]
    pub fn with_language(mut self, language: Language) -> Self {
        self.language = Some(language);
        self
    }

    /// Use `theme` for this run (`--theme`).
    #[must_use]
    pub fn with_theme(mut self, theme: ThemeMode) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn with_dark_scheme(mut self, id: impl Into<String>) -> Result<Self, OverrideError> {
        let id = id.into();
        if find_scheme(&id).is_none() {
            return Err(OverrideError::UnknownScheme);
        }
        self.dark_scheme = Some(id);
        Ok(self)
    }
    pub fn with_light_scheme(mut self, id: impl Into<String>) -> Result<Self, OverrideError> {
        let id = id.into();
        if find_scheme(&id).is_none() {
            return Err(OverrideError::UnknownScheme);
        }
        self.light_scheme = Some(id);
        Ok(self)
    }
    pub fn with_tui_scheme_source(mut self, source: ThemeSchemeSource) -> Self {
        self.tui_scheme_source = Some(source);
        self
    }
    pub fn with_tui_scheme(mut self, id: impl Into<String>) -> Result<Self, OverrideError> {
        let id = id.into();
        if find_scheme(&id).is_none() {
            return Err(OverrideError::UnknownScheme);
        }
        self.tui_scheme = Some(id);
        Ok(self)
    }
    pub fn with_color_depth(mut self, depth: ColorDepth) -> Self {
        self.color_depth = Some(depth);
        self
    }

    /// Set read-only for this run (`--read-only`).
    #[must_use]
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = Some(read_only);
        self
    }

    /// Use the scan depth `depth` for this run (`--max-depth`).
    ///
    /// # Errors
    ///
    /// Returns [`OverrideError::ScanDepthZero`] when `depth` is 0.
    pub fn with_max_depth(mut self, depth: usize) -> Result<Self, OverrideError> {
        if depth == 0 {
            return Err(OverrideError::ScanDepthZero);
        }
        self.max_depth = Some(depth);
        Ok(self)
    }

    /// Add `patterns` after the ignore patterns of the settings for this run
    /// (`--ignore`).
    ///
    /// # Errors
    ///
    /// Returns [`OverrideError::InvalidIgnorePattern`] when a pattern is not
    /// a valid glob.
    pub fn with_extra_ignore(mut self, patterns: Vec<String>) -> Result<Self, OverrideError> {
        check_globs(&patterns).map_err(|index| OverrideError::InvalidIgnorePattern { index })?;
        self.extra_ignore = patterns;
        Ok(self)
    }

    /// Return the settings file path of the command line.
    pub fn config(&self) -> Option<&Path> {
        self.config.as_deref()
    }

    /// Return the language of the command line.
    pub fn language(&self) -> Option<Language> {
        self.language
    }

    /// Return the theme mode of the command line.
    pub fn theme(&self) -> Option<ThemeMode> {
        self.theme
    }
    pub fn dark_scheme(&self) -> Option<&str> {
        self.dark_scheme.as_deref()
    }
    pub fn light_scheme(&self) -> Option<&str> {
        self.light_scheme.as_deref()
    }
    pub fn tui_scheme_source(&self) -> Option<ThemeSchemeSource> {
        self.tui_scheme_source
    }
    pub fn tui_scheme(&self) -> Option<&str> {
        self.tui_scheme.as_deref()
    }
    pub fn color_depth(&self) -> Option<ColorDepth> {
        self.color_depth
    }

    /// Return the read-only value of the command line.
    pub fn read_only(&self) -> Option<bool> {
        self.read_only
    }

    /// Return the scan depth of the command line.
    pub fn max_depth(&self) -> Option<usize> {
        self.max_depth
    }

    /// Return the extra ignore patterns of the command line.
    pub fn extra_ignore(&self) -> &[String] {
        &self.extra_ignore
    }
}

/// An invalid value for [`Overrides`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverrideError {
    /// The scan depth is 0.
    ScanDepthZero,
    /// The ignore pattern at `index` is not a valid glob. `None` means that
    /// the patterns together are too large to compile.
    InvalidIgnorePattern {
        /// The position of the pattern, starting at 0.
        index: Option<usize>,
    },
    /// A scheme ID is not in the built-in catalog.
    UnknownScheme,
}

impl fmt::Display for OverrideError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ScanDepthZero => formatter.write_str("the scan depth must be 1 or more"),
            Self::InvalidIgnorePattern { index: Some(index) } => {
                write!(
                    formatter,
                    "ignore pattern {} is not a valid glob",
                    index + 1
                )
            }
            Self::InvalidIgnorePattern { index: None } => {
                formatter.write_str("the ignore patterns are too large to compile")
            }
            Self::UnknownScheme => formatter.write_str("unknown color scheme"),
        }
    }
}

impl std::error::Error for OverrideError {}

/// Check that each pattern of `patterns` is a valid glob. Return the
/// position of the first invalid pattern, or `None` when the patterns
/// together are too large to compile.
pub(super) fn check_globs<S: AsRef<str>>(patterns: &[S]) -> Result<(), Option<usize>> {
    NamePatterns::new(patterns)
        .map(|_| ())
        .map_err(|error| match error {
            PatternError::InvalidGlob { index } => Some(index),
            PatternError::TooComplex => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_mode_reads_and_prints_the_three_words() {
        for (word, mode) in [
            ("system", ThemeMode::System),
            ("light", ThemeMode::Light),
            ("dark", ThemeMode::Dark),
            ("Dark", ThemeMode::Dark),
        ] {
            assert_eq!(word.parse::<ThemeMode>(), Ok(mode));
            assert_eq!(mode.to_string(), word.to_ascii_lowercase());
        }
    }

    #[test]
    fn theme_mode_refuses_other_words() {
        for word in ["", "auto", "darker"] {
            let error = word.parse::<ThemeMode>().unwrap_err();
            assert_eq!(error, UnknownThemeMode(word.to_owned()));
            assert!(error.to_string().contains("system, light, dark"));
        }
    }

    #[test]
    fn language_setting_reads_system_and_language_codes() {
        assert_eq!("system".parse(), Ok(LanguageSetting::System));
        assert_eq!("SYSTEM".parse(), Ok(LanguageSetting::System));
        assert_eq!("ru".parse(), Ok(LanguageSetting::Fixed(Language::Ru)));
        assert_eq!(
            "fr".parse::<LanguageSetting>(),
            Err(UnknownLanguageSetting("fr".to_owned()))
        );
        assert_eq!(LanguageSetting::Fixed(Language::Zh).to_string(), "zh");
        assert_eq!(LanguageSetting::System.to_string(), "system");
    }

    #[test]
    fn overrides_keep_each_value() {
        let overrides = Overrides::default()
            .with_config("/fictional/settings.toml")
            .with_language(Language::De)
            .with_theme(ThemeMode::Light)
            .with_read_only(true)
            .with_max_depth(3)
            .unwrap()
            .with_extra_ignore(vec!["old-*".to_owned()])
            .unwrap();

        assert_eq!(
            overrides.config(),
            Some(Path::new("/fictional/settings.toml"))
        );
        assert_eq!(overrides.language(), Some(Language::De));
        assert_eq!(overrides.theme(), Some(ThemeMode::Light));
        assert_eq!(overrides.read_only(), Some(true));
        assert_eq!(overrides.max_depth(), Some(3));
        assert_eq!(overrides.extra_ignore(), ["old-*"]);
    }

    #[test]
    fn overrides_refuse_scan_depth_zero() {
        let error = Overrides::default().with_max_depth(0).unwrap_err();
        assert_eq!(error, OverrideError::ScanDepthZero);
        assert!(error.to_string().contains("scan depth"));
    }

    #[test]
    fn overrides_refuse_an_invalid_ignore_pattern() {
        let error = Overrides::default()
            .with_extra_ignore(vec!["*.tmp".to_owned(), "[z-a]".to_owned()])
            .unwrap_err();
        assert_eq!(
            error,
            OverrideError::InvalidIgnorePattern { index: Some(1) }
        );
        assert_eq!(error.to_string(), "ignore pattern 2 is not a valid glob");
    }
}
