//! Draft and explicit disclosures for one revision of a user.

use super::{Help, Texts, actions, text};
use ClusterChange::{Keep, Remove, Set};
use ClusterValue::{Absent, Invalid, Present, Protected};
use UserFieldDto as Field;
use UserFieldDto::*;
use UserModeDto as Mode;
use actions::Field as Input;
use kubesmith_app::commands::*;
use kubesmith_core::{
    inspect::secrets::{self, SecretPart, SecretPatterns},
    schema,
    settings::{Key, Loaded, ProblemPlace, SecretArgPatterns, SecretEnvPatterns},
};

mod commands;
mod controls;
mod credentials;
mod input;
mod rows;

pub(super) use commands::{Pending, Reply};
pub(in crate::screen) use controls::{Control, Section, key, label};
pub(in crate::screen) use credentials::{Popup, View};
pub(in crate::screen) use rows::{Cell, Index};

type Value = ClusterValue<String>;
pub(in crate::screen) const MASK: &str = "••••••••••••••••";

pub(crate) struct Patterns {
    arguments: Option<SecretPatterns>,
    environment: SecretEnvPatterns,
    pub invalid_environment: bool,
}
impl Default for Patterns {
    fn default() -> Self {
        Self {
            arguments: Some(SecretPatterns::default()),
            environment: SecretEnvPatterns::default(),
            invalid_environment: false,
        }
    }
}
impl Patterns {
    pub fn from_settings(settings: &Loaded) -> Self {
        let arguments = match settings.secret_arg_patterns().value {
            SecretArgPatterns::BuiltIn => Some(SecretPatterns::default()),
            SecretArgPatterns::User(patterns) => SecretPatterns::new(&patterns).ok(),
        };
        Self {
            arguments,
            environment: settings.secret_env_patterns().value,
            invalid_environment: settings
                .problems()
                .iter()
                .any(|v| v.place == ProblemPlace::Key(Key::SecretEnvPatterns)),
        }
    }
}

struct Slot {
    original: Value,
    input: Input,
}
impl Slot {
    fn new(original: Value) -> Self {
        let value = match &original {
            Present { value } => value.clone(),
            _ => String::new(),
        };
        Self {
            original,
            input: Input::new("user-edit", value),
        }
    }
    fn assigned(&self) -> bool {
        if self.input.changed {
            !self.input.value.is_empty()
        } else {
            !matches!(self.original, Absent)
        }
    }
    fn change(&self, scalar: bool) -> ClusterChange<String> {
        if !self.input.changed {
            Keep {}
        } else if scalar && self.input.value.is_empty() {
            Remove {}
        } else {
            Set {
                value: self.input.value.clone(),
            }
        }
    }
    fn reset(&mut self) {
        *self = Self::new(self.original.clone());
    }
    fn clear(&mut self) {
        self.input = Input::new("user-edit", String::new());
        self.input.changed = true;
    }
}

pub(in crate::screen) struct UserForm {
    pub subject: FileSubjectDto,
    pub detail: Option<UserDetailDto>,
    pub focus: Control,
    pub section: Section,
    pub impersonation: bool,
    pub extensions: bool,
    pub stale: bool,
    pub error: Option<String>,
    pub reveal: bool,
    pub scroll: Help,
    pub popup: Option<Popup>,
    pub importing: Option<Field>,
    path: Input,
    fields: Vec<(Field, Slot)>,
    tables: Vec<rows::Table>,
    info: ClusterValue<bool>,
    info_change: ClusterChange<bool>,
    pub review_modes: bool,
    clear_exec: bool,
    clear_provider: bool,
    presets: Vec<UserPresetDto>,
    pub selection: usize,
    parameters: Vec<Input>,
    preset: Option<UserPresetInputDto>,
}

masked_debug!(Slot, UserForm);

const EXEC_FIELDS: [Field; 4] = [
    ExecCommand,
    ExecApiVersion,
    ExecInteractiveMode,
    ExecInstallHint,
];

impl UserForm {
    pub(super) fn new(subject: FileSubjectDto, detail: Option<UserDetailDto>) -> Self {
        let fields = [
            Name,
            Token,
            TokenFile,
            ClientCertificate,
            ClientCertificateData,
            ClientKey,
            ClientKeyData,
            Username,
            Password,
            ExecCommand,
            ExecApiVersion,
            ExecInteractiveMode,
            ExecInstallHint,
            ProviderName,
            Impersonate,
            ImpersonateUid,
        ]
        .into_iter()
        .map(|field| {
            let value = detail
                .as_ref()
                .and_then(|d| d.text.iter().find(|t| t.field == field))
                .map_or(Absent, |v| v.value.clone());
            (field, Slot::new(value))
        })
        .collect();
        let info = detail
            .as_ref()
            .map_or(Absent, |d| d.provide_cluster_info.clone());
        let tables = rows::tables(detail.as_ref());
        let presets = user_preset_catalog();
        let selection = presets
            .iter()
            .position(|p| p.id == UserPresetIdDto::Custom)
            .unwrap_or_default();
        let mut form = Self {
            subject,
            detail,
            focus: Control::Scalar(Name),
            section: Section::Token,
            impersonation: false,
            extensions: false,
            stale: false,
            error: None,
            reveal: true,
            scroll: Help::default(),
            popup: None,
            importing: None,
            path: Input::new("user-import-path", String::new()),
            fields,
            tables,
            info,
            info_change: Keep {},
            review_modes: false,
            clear_exec: false,
            clear_provider: false,
            presets,
            selection,
            parameters: vec![],
            preset: None,
        };
        form.section = Section::ALL
            .into_iter()
            .find(|s| form.populated(*s))
            .unwrap_or(Section::Token);
        form
    }
    fn target(&self) -> UserTargetDto {
        self.detail
            .as_ref()
            .map_or(UserTargetDto::New {}, |d| UserTargetDto::Existing {
                entry: d.entry.clone(),
            })
    }
    pub fn modified(&self) -> bool {
        self.fields
            .iter()
            .any(|(_, s)| s.input.changed || s.input.overflow)
            || self.tables.iter().any(|t| t.modified())
            || self.parameters.iter().any(|p| p.changed || p.overflow)
            || self.preset.is_some()
            || self.review_modes
            || self.path.changed
            || self.clear_exec
            || self.clear_provider
            || !matches!(self.info_change, Keep {})
    }
    pub fn input(&self, field: Field) -> Option<&Input> {
        self.slot(field).map(|s| &s.input)
    }
    fn slot(&self, field: Field) -> Option<&Slot> {
        self.fields
            .iter()
            .find(|(k, _)| *k == field)
            .map(|(_, s)| s)
    }
    fn slot_mut(&mut self, field: Field) -> Option<&mut Slot> {
        self.fields
            .iter_mut()
            .find(|(k, _)| *k == field)
            .map(|(_, s)| s)
    }
    fn assigned(&self, field: Field) -> bool {
        self.slot(field).is_some_and(Slot::assigned)
    }
    pub fn populated(&self, section: Section) -> bool {
        match section {
            Section::Token => self.assigned(Token) || self.assigned(TokenFile),
            Section::Certificate => [
                ClientCertificate,
                ClientCertificateData,
                ClientKey,
                ClientKeyData,
            ]
            .into_iter()
            .any(|f| self.assigned(f)),
            Section::Basic => self.assigned(Username) || self.assigned(Password),
            Section::Exec => {
                !self.clear_exec
                    && (self.detail.as_ref().is_some_and(|d| d.has_exec)
                        || self.preset.is_some()
                        || EXEC_FIELDS.into_iter().any(|f| self.assigned(f))
                        || self.tables.iter().any(|t| t.exec() && t.modified()))
            }
            Section::Provider => {
                !self.clear_provider
                    && (self.detail.as_ref().is_some_and(|d| d.has_provider)
                        || self.assigned(ProviderName)
                        || self
                            .tables
                            .iter()
                            .any(|t| t.field == ProviderConfig && t.modified()))
            }
        }
    }
    pub fn method(&self) -> &'static str {
        let mut methods = Section::ALL.into_iter().filter(|s| self.populated(*s));
        match (methods.next(), methods.next()) {
            (None, _) => "user-auth-none",
            (Some(s), None) => s.key(),
            _ => "user-auth-multiple",
        }
    }

    fn info_value(&self) -> Option<bool> {
        match (&self.info_change, &self.info) {
            (Set { value }, _) | (Keep {}, Present { value }) => Some(*value),
            _ => None,
        }
    }
    fn draft(&self) -> Result<UserDraftDto, Control> {
        let mut draft = UserDraftDto {
            preset: self.preset.clone(),
            review_modes: self.review_modes,
            clear_provider: self.clear_provider,
            clear_exec: self.clear_exec,
            provide_cluster_info: self.info_change.clone(),
            ..UserDraftDto::default()
        };
        for (field, slot) in &self.fields {
            if slot.input.overflow {
                return Err(Control::Scalar(*field));
            }
            if !slot.input.changed {
                continue;
            }
            let change = slot.change(true);
            if matches!(field, ClientCertificateData | ClientKeyData) {
                let change = match change {
                    Set { value } => Set {
                        value: ClusterBundleDto::Base64 { value },
                    },
                    _ => Remove {},
                };
                if *field == ClientCertificateData {
                    draft.certificate_data = change;
                } else {
                    draft.key_data = change;
                }
            } else {
                draft.text.push(UserTextEditDto {
                    field: *field,
                    change,
                });
            }
        }
        for table in &self.tables {
            table.append_to(&mut draft)?;
        }
        Ok(draft)
    }
    fn select_preset(&mut self, forward: bool) {
        let n = self.presets.len();
        if n == 0 {
            return;
        }
        self.selection = (self.selection + if forward { 1 } else { n - 1 }) % n;
        self.parameters = self.presets[self.selection]
            .parameters
            .iter()
            .map(|_| Input::new("user-exec-preset", String::new()))
            .collect();
    }
    fn proposal(&self) -> Result<UserPresetInputDto, Control> {
        let choice = &self.presets[self.selection];
        let mut parameters = vec![];
        for (i, (param, input)) in choice.parameters.iter().zip(&self.parameters).enumerate() {
            if input.overflow || param.required && input.value.trim().is_empty() {
                return Err(Control::Parameter(i));
            }
            if !input.value.is_empty() {
                parameters.push(UserParameterInputDto {
                    id: param.id,
                    value: input.value.clone(),
                });
            }
        }
        Ok(UserPresetInputDto {
            id: choice.id,
            parameters,
        })
    }
    fn install(&mut self, proposal: UserPresetInputDto, preview: UserPresetPreviewDto) {
        for field in EXEC_FIELDS {
            if let Some(slot) = self.slot_mut(field) {
                *slot = Slot::new(
                    preview
                        .text
                        .iter()
                        .find(|t| t.field == field)
                        .map_or(Absent, |v| v.value.clone()),
                );
            }
        }
        self.info = preview.provide_cluster_info;
        self.info_change = Keep {};
        self.tables.retain(|t| !t.exec());
        self.tables
            .extend(rows::exec_tables(&preview.arguments, &preview.environment));
        self.preset = Some(proposal);
        self.clear_exec = false;
        self.parameters.clear();
        self.selection = self
            .presets
            .iter()
            .position(|p| p.id == UserPresetIdDto::Custom)
            .unwrap_or_default();
        self.focus = Control::Scalar(ExecCommand);
        self.reveal = true;
    }
}
