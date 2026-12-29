use crossterm::event::{KeyCode, KeyEvent};
use kubesmith_app::AppError;
use kubesmith_app::commands::{
    LanguageDto, SettingsContext, SettingsEditorResponseDto, SettingsKeyDto, SettingsPending,
    SettingsRevisionArgs, SettingsSetArgs, SettingsValueDto, ThemeDto, settings_apply,
    settings_cancel, settings_preview, settings_reload, settings_revert, settings_set,
};

use super::Action;
use super::text::Texts;

const SECTION_KEYS: [&str; 4] = [
    "settings-section-general",
    "settings-section-sources",
    "settings-section-files",
    "settings-section-secrets",
];
pub(super) const SECTION_COUNT: usize = SECTION_KEYS.len();
const GENERAL_KEYS: [SettingsKeyDto; 7] = [
    SettingsKeyDto::Language,
    SettingsKeyDto::ThemeMode,
    SettingsKeyDto::DarkScheme,
    SettingsKeyDto::LightScheme,
    SettingsKeyDto::TuiSchemeSource,
    SettingsKeyDto::TuiScheme,
    SettingsKeyDto::TuiColorDepth,
];
const SOURCE_KEYS: [SettingsKeyDto; 3] = [
    SettingsKeyDto::SourceFiles,
    SettingsKeyDto::SourceFolders,
    SettingsKeyDto::RecentSources,
];
const FILE_KEYS: [SettingsKeyDto; 5] = [
    SettingsKeyDto::MaxDepth,
    SettingsKeyDto::Ignore,
    SettingsKeyDto::BackupPatterns,
    SettingsKeyDto::BackupBeforeFirstWrite,
    SettingsKeyDto::ReadOnly,
];
const SECRET_KEYS: [SettingsKeyDto; 2] = [
    SettingsKeyDto::SecretArgPatterns,
    SettingsKeyDto::SecretEnvPatterns,
];

pub(super) struct State {
    pub(super) context: SettingsContext,
    pub(super) response: Option<SettingsEditorResponseDto>,
    pending: Option<SettingsPending>,
    pub(super) section: usize,
    pub(super) selected: usize,
    pub(super) editing: Option<String>,
    pub(super) preview: Option<String>,
    pub(super) notice: Option<String>,
}

impl State {
    pub(super) fn new(context: SettingsContext) -> Self {
        Self {
            context,
            response: None,
            pending: None,
            section: 0,
            selected: 0,
            editing: None,
            preview: None,
            notice: None,
        }
    }

    pub(super) fn open(&mut self) {
        self.notice = None;
        self.preview = None;
        self.response = None;
        self.editing = None;
        self.request(self.context.detail());
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(pending) = self.pending.as_mut() else {
            return false;
        };
        match pending.poll() {
            Ok(Some(response)) => {
                self.preview = response.preview.clone();
                self.response = Some(response);
                self.pending = None;
                true
            }
            Ok(None) => false,
            Err(error) => {
                self.notice = Some(error.message().to_owned());
                self.pending = None;
                true
            }
        }
    }

    pub(super) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn section_label(&self, texts: Texts) -> &'static str {
        texts.label(SECTION_KEYS[self.section])
    }

    pub(super) fn section_label_at(&self, index: usize, texts: Texts) -> &'static str {
        texts.label(SECTION_KEYS[index])
    }

    pub(super) fn keys(&self) -> &[SettingsKeyDto] {
        match self.section {
            0 => &GENERAL_KEYS,
            1 => &SOURCE_KEYS,
            2 => &FILE_KEYS,
            _ => &SECRET_KEYS,
        }
    }

    pub(super) fn key(&self) -> SettingsKeyDto {
        self.keys()[self.selected]
    }

    pub(super) fn key_label_for(&self, key: SettingsKeyDto, texts: Texts) -> &'static str {
        texts.label(key_name(key))
    }

    pub(super) fn origin_text_for(&self, key: SettingsKeyDto, texts: Texts) -> String {
        let Some(response) = &self.response else {
            return String::new();
        };
        match setting_origin(response, key) {
            kubesmith_app::commands::SettingsEditorOriginDto::BuiltIn => {
                texts.label("settings-origin-built-in").to_owned()
            }
            kubesmith_app::commands::SettingsEditorOriginDto::UserFile => {
                texts.label("settings-origin-user-file").to_owned()
            }
            kubesmith_app::commands::SettingsEditorOriginDto::SystemFile { path } => {
                format!("{}: {path}", texts.label("settings-origin-system-file"))
            }
            kubesmith_app::commands::SettingsEditorOriginDto::Override => {
                texts.label("settings-origin-override").to_owned()
            }
        }
    }

    pub(super) fn is_overridden(&self, key: SettingsKeyDto) -> bool {
        let Some(response) = &self.response else {
            return false;
        };
        match key {
            SettingsKeyDto::Language => response.settings.language.overridden,
            SettingsKeyDto::ThemeMode => response.settings.theme.overridden,
            SettingsKeyDto::DarkScheme => response.settings.dark_scheme.overridden,
            SettingsKeyDto::LightScheme => response.settings.light_scheme.overridden,
            SettingsKeyDto::TuiSchemeSource => response.settings.tui_scheme_source.overridden,
            SettingsKeyDto::TuiScheme => response.settings.tui_scheme.overridden,
            SettingsKeyDto::TuiColorDepth => response.settings.tui_color_depth.overridden,
            SettingsKeyDto::SourceFiles => response.settings.source_files.overridden,
            SettingsKeyDto::SourceFolders => response.settings.source_folders.overridden,
            SettingsKeyDto::RecentSources => response.settings.recent_sources.overridden,
            SettingsKeyDto::MaxDepth => response.settings.max_depth.overridden,
            SettingsKeyDto::Ignore => response.settings.ignore.overridden,
            SettingsKeyDto::BackupPatterns => response.settings.backup_patterns.overridden,
            SettingsKeyDto::BackupBeforeFirstWrite => response.settings.backup.overridden,
            SettingsKeyDto::ReadOnly => response.settings.read_only.overridden,
            SettingsKeyDto::SecretArgPatterns => response.settings.secret_arg_patterns.overridden,
            SettingsKeyDto::SecretEnvPatterns => response.settings.secret_env_patterns.overridden,
        }
    }

    pub(super) fn value_text(&self) -> String {
        let Some(response) = &self.response else {
            return String::new();
        };
        value_text(response, self.key())
    }

    pub(super) fn value_text_for(&self, key: SettingsKeyDto) -> String {
        self.response
            .as_ref()
            .map_or_else(String::new, |response| value_text(response, key))
    }

    pub(super) fn handle(&mut self, key: KeyEvent, texts: Texts) -> Action {
        if let Some(editing) = &mut self.editing {
            match key.code {
                KeyCode::Esc => self.editing = None,
                KeyCode::Enter => {
                    let value = std::mem::take(editing);
                    self.editing = None;
                    self.commit(value, texts);
                }
                KeyCode::Backspace => {
                    editing.pop();
                }
                KeyCode::Char(character) if key.modifiers.is_empty() => editing.push(character),
                _ => return Action::None,
            }
            return Action::Redraw;
        }
        if key.code == KeyCode::Esc {
            self.preview = None;
            self.response = None;
            self.notice = None;
            self.pending = None;
            return Action::Redraw;
        }
        if self.pending.is_some() {
            return Action::None;
        }
        match key.code {
            KeyCode::Left => {
                self.section = self.section.saturating_sub(1);
                self.selected = 0;
            }
            KeyCode::Right => {
                self.section = (self.section + 1).min(SECTION_KEYS.len() - 1);
                self.selected = 0;
            }
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(self.keys().len() - 1),
            KeyCode::Enter | KeyCode::Char('e') => {
                if self.is_overridden(self.key()) {
                    self.notice = Some(texts.label("settings-override").to_owned());
                    return Action::Redraw;
                }
                if self.key() == SettingsKeyDto::BackupBeforeFirstWrite
                    || self.key() == SettingsKeyDto::ReadOnly
                {
                    let value = self.value_text() != "true";
                    self.commit(value.to_string(), texts);
                } else {
                    self.editing = Some(self.value_text());
                }
            }
            KeyCode::Char('a') if key.modifiers.is_empty() => {
                if let Some(response) = &self.response {
                    let revision = response.revision.clone();
                    self.request(settings_apply(
                        &self.context,
                        SettingsRevisionArgs { revision },
                    ));
                }
            }
            KeyCode::Char('c') if key.modifiers.is_empty() => {
                if let Some(response) = &self.response {
                    let revision = response.revision.clone();
                    self.request(settings_cancel(
                        &self.context,
                        SettingsRevisionArgs { revision },
                    ));
                }
            }
            KeyCode::Char('p') if key.modifiers.is_empty() => {
                if let Some(response) = &self.response {
                    let revision = response.revision.clone();
                    self.request(settings_preview(
                        &self.context,
                        SettingsRevisionArgs { revision },
                    ));
                }
            }
            KeyCode::Char('r') if key.modifiers.is_empty() => {
                if let Some(response) = &self.response {
                    let revision = response.revision.clone();
                    self.request(settings_reload(
                        &self.context,
                        SettingsRevisionArgs { revision },
                    ));
                }
            }
            KeyCode::Char('v') if key.modifiers.is_empty() => {
                if let Some(response) = &self.response {
                    let revision = response.revision.clone();
                    self.request(settings_revert(
                        &self.context,
                        kubesmith_app::commands::SettingsMutationArgs {
                            revision,
                            key: self.key(),
                        },
                    ));
                }
            }
            _ => return Action::None,
        }
        Action::Redraw
    }

    pub(super) fn paste(&mut self, value: &str) -> Action {
        if let Some(editing) = &mut self.editing {
            editing.push_str(value);
            Action::Redraw
        } else {
            Action::None
        }
    }

    fn commit(&mut self, text: String, _texts: Texts) {
        let Some(response) = &self.response else {
            return;
        };
        let value = match self.key() {
            SettingsKeyDto::Language => SettingsValueDto::Language {
                value: match text.as_str() {
                    "ru" => LanguageDto::Ru,
                    "es" => LanguageDto::Es,
                    "de" => LanguageDto::De,
                    "zh" => LanguageDto::Zh,
                    "system" => LanguageDto::System,
                    _ => LanguageDto::En,
                },
            },
            SettingsKeyDto::ThemeMode => SettingsValueDto::Theme {
                value: match text.as_str() {
                    "light" => ThemeDto::Light,
                    "dark" => ThemeDto::Dark,
                    _ => ThemeDto::System,
                },
            },
            SettingsKeyDto::MaxDepth => match text.parse() {
                Ok(value) => SettingsValueDto::Count { value },
                Err(_) => {
                    self.notice = Some("invalid scan depth".to_owned());
                    return;
                }
            },
            SettingsKeyDto::BackupBeforeFirstWrite | SettingsKeyDto::ReadOnly => {
                SettingsValueDto::Bool {
                    value: text == "true",
                }
            }
            _ => SettingsValueDto::List {
                value: text.lines().map(str::to_owned).collect(),
            },
        };
        self.request(settings_set(
            &self.context,
            SettingsSetArgs {
                revision: response.revision.clone(),
                key: self.key(),
                value,
            },
        ));
    }

    fn request(&mut self, request: Result<SettingsPending, AppError>) {
        match request {
            Ok(pending) => self.pending = Some(pending),
            Err(error) => self.notice = Some(error.message().to_owned()),
        }
    }
}

fn key_name(key: SettingsKeyDto) -> &'static str {
    match key {
        SettingsKeyDto::Language => "settings-language",
        SettingsKeyDto::ThemeMode => "settings-theme",
        SettingsKeyDto::DarkScheme => "settings-dark-scheme",
        SettingsKeyDto::LightScheme => "settings-light-scheme",
        SettingsKeyDto::TuiSchemeSource => "settings-tui-scheme-source",
        SettingsKeyDto::TuiScheme => "settings-tui-scheme",
        SettingsKeyDto::TuiColorDepth => "settings-tui-color-depth",
        SettingsKeyDto::SourceFiles => "settings-source-files",
        SettingsKeyDto::SourceFolders => "settings-source-folders",
        SettingsKeyDto::RecentSources => "settings-recent-sources",
        SettingsKeyDto::MaxDepth => "settings-max-depth",
        SettingsKeyDto::Ignore => "settings-ignore",
        SettingsKeyDto::BackupPatterns => "settings-backup-patterns",
        SettingsKeyDto::BackupBeforeFirstWrite => "settings-backup-before-write",
        SettingsKeyDto::ReadOnly => "settings-read-only",
        SettingsKeyDto::SecretArgPatterns => "settings-secret-arg-patterns",
        SettingsKeyDto::SecretEnvPatterns => "settings-secret-env-patterns",
    }
}

fn value_text(response: &SettingsEditorResponseDto, key: SettingsKeyDto) -> String {
    let value = match key {
        SettingsKeyDto::Language => language_text(response.settings.language.value.clone()),
        SettingsKeyDto::ThemeMode => theme_text(response.settings.theme.value),
        SettingsKeyDto::DarkScheme => response.settings.dark_scheme.value.clone(),
        SettingsKeyDto::LightScheme => response.settings.light_scheme.value.clone(),
        SettingsKeyDto::TuiSchemeSource => response.settings.tui_scheme_source.value.clone(),
        SettingsKeyDto::TuiScheme => response.settings.tui_scheme.value.clone(),
        SettingsKeyDto::TuiColorDepth => response.settings.tui_color_depth.value.clone(),
        SettingsKeyDto::SourceFiles => response.settings.source_files.value.join("\n"),
        SettingsKeyDto::SourceFolders => response.settings.source_folders.value.join("\n"),
        SettingsKeyDto::RecentSources => response.settings.recent_sources.value.join("\n"),
        SettingsKeyDto::MaxDepth => response.settings.max_depth.value.to_string(),
        SettingsKeyDto::Ignore => response.settings.ignore.value.join("\n"),
        SettingsKeyDto::BackupPatterns => response.settings.backup_patterns.value.join("\n"),
        SettingsKeyDto::BackupBeforeFirstWrite => response.settings.backup.value.to_string(),
        SettingsKeyDto::ReadOnly => response.settings.read_only.value.to_string(),
        SettingsKeyDto::SecretArgPatterns => response
            .settings
            .secret_arg_patterns
            .value
            .patterns
            .join("\n"),
        SettingsKeyDto::SecretEnvPatterns => response
            .settings
            .secret_env_patterns
            .value
            .patterns
            .join("\n"),
    };
    response
        .changes
        .iter()
        .find(|change| change.key == key)
        .and_then(|change| change.after.as_ref())
        .map_or(value, value_text_value)
}

fn language_text(value: LanguageDto) -> String {
    match value {
        LanguageDto::System => "system",
        LanguageDto::En => "en",
        LanguageDto::Ru => "ru",
        LanguageDto::Es => "es",
        LanguageDto::De => "de",
        LanguageDto::Zh => "zh",
    }
    .to_owned()
}

fn theme_text(value: ThemeDto) -> String {
    match value {
        ThemeDto::System => "system",
        ThemeDto::Light => "light",
        ThemeDto::Dark => "dark",
    }
    .to_owned()
}

fn setting_origin(
    response: &SettingsEditorResponseDto,
    key: SettingsKeyDto,
) -> &kubesmith_app::commands::SettingsEditorOriginDto {
    match key {
        SettingsKeyDto::Language => &response.settings.language.origin,
        SettingsKeyDto::ThemeMode => &response.settings.theme.origin,
        SettingsKeyDto::DarkScheme => &response.settings.dark_scheme.origin,
        SettingsKeyDto::LightScheme => &response.settings.light_scheme.origin,
        SettingsKeyDto::TuiSchemeSource => &response.settings.tui_scheme_source.origin,
        SettingsKeyDto::TuiScheme => &response.settings.tui_scheme.origin,
        SettingsKeyDto::TuiColorDepth => &response.settings.tui_color_depth.origin,
        SettingsKeyDto::SourceFiles => &response.settings.source_files.origin,
        SettingsKeyDto::SourceFolders => &response.settings.source_folders.origin,
        SettingsKeyDto::RecentSources => &response.settings.recent_sources.origin,
        SettingsKeyDto::MaxDepth => &response.settings.max_depth.origin,
        SettingsKeyDto::Ignore => &response.settings.ignore.origin,
        SettingsKeyDto::BackupPatterns => &response.settings.backup_patterns.origin,
        SettingsKeyDto::BackupBeforeFirstWrite => &response.settings.backup.origin,
        SettingsKeyDto::ReadOnly => &response.settings.read_only.origin,
        SettingsKeyDto::SecretArgPatterns => &response.settings.secret_arg_patterns.origin,
        SettingsKeyDto::SecretEnvPatterns => &response.settings.secret_env_patterns.origin,
    }
}

fn value_text_value(value: &SettingsValueDto) -> String {
    match value {
        SettingsValueDto::Language { value } => match value {
            LanguageDto::System => "system",
            LanguageDto::En => "en",
            LanguageDto::Ru => "ru",
            LanguageDto::Es => "es",
            LanguageDto::De => "de",
            LanguageDto::Zh => "zh",
        }
        .to_owned(),
        SettingsValueDto::Theme { value } => match value {
            ThemeDto::System => "system",
            ThemeDto::Light => "light",
            ThemeDto::Dark => "dark",
        }
        .to_owned(),
        SettingsValueDto::Scheme { value }
        | SettingsValueDto::SchemeSource { value }
        | SettingsValueDto::ColorDepth { value } => value.clone(),
        SettingsValueDto::Bool { value } => value.to_string(),
        SettingsValueDto::Count { value } => value.to_string(),
        SettingsValueDto::List { value } => value.join("\n"),
    }
}
