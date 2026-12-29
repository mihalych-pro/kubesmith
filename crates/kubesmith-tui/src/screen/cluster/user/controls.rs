//! Build the same ordered controls for drawing and keyboard navigation.

use super::*;
use kubesmith_core::inspect::jwt::looks_like_jwt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::screen) enum Section {
    Token,
    Certificate,
    Exec,
    Provider,
    Basic,
}
impl Section {
    pub const ALL: [Self; 5] = [
        Self::Token,
        Self::Certificate,
        Self::Exec,
        Self::Provider,
        Self::Basic,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Token => "user-auth-token",
            Self::Certificate => "user-auth-certificate",
            Self::Exec => "user-auth-exec",
            Self::Provider => "user-auth-provider",
            Self::Basic => "user-auth-basic",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::screen) enum Control {
    Scalar(Field),
    Choose(Section),
    Cell(Index, Cell),
    Type(Index),
    Add(Field, Option<usize>),
    Up(Index),
    Down(Index),
    Delete(Index),
    Impersonation,
    ExtensionList,
    Clear(Field),
    Preset,
    Parameter(usize),
    Propose,
    Preview,
    ReviewModes,
    Info,
    Reveal(Field, Option<Index>),
    Jwt(Option<Index>),
    Import(Field),
    Path,
    Inspect,
    Apply,
    Cancel,
    Proceed,
    Close,
}
pub(in crate::screen) fn key(field: Field) -> &'static str {
    match field {
        User => "NamedAuthInfo.user",
        Name => "NamedAuthInfo.name",
        Token => "AuthInfo.token",
        TokenFile => "AuthInfo.tokenFile",
        ClientCertificate => "AuthInfo.client-certificate",
        ClientCertificateData => "AuthInfo.client-certificate-data",
        ClientKey => "AuthInfo.client-key",
        ClientKeyData => "AuthInfo.client-key-data",
        Username => "AuthInfo.username",
        Password => "AuthInfo.password",
        Exec => "AuthInfo.exec",
        ExecCommand => "ExecConfig.command",
        ExecApiVersion => "ExecConfig.apiVersion",
        ExecInteractiveMode => "ExecConfig.interactiveMode",
        ExecInstallHint => "ExecConfig.installHint",
        ExecProvideClusterInfo => "ExecConfig.provideClusterInfo",
        ExecArguments => "ExecConfig.args",
        ExecEnvironment => "ExecConfig.env",
        Provider => "AuthInfo.auth-provider",
        ProviderName => "AuthProviderConfig.name",
        ProviderConfig => "AuthProviderConfig.config",
        Impersonate => "AuthInfo.as",
        ImpersonateUid => "AuthInfo.as-uid",
        ImpersonateGroups => "AuthInfo.as-groups",
        ImpersonateExtra => "AuthInfo.as-user-extra",
        Extensions => "AuthInfo.extensions",
    }
}
pub(in crate::screen) fn label(t: Texts, k: &str) -> &'static str {
    schema::help(k, t.0).map_or_else(|| t.label(k), |h| &h.title)
}
pub(in crate::screen) fn hint(t: Texts, k: &str) -> &'static str {
    schema::help(k, t.0).map_or_else(|| t.help(k), |h| &h.hint)
}

impl Control {
    pub fn text(self) -> bool {
        matches!(
            self,
            Self::Scalar(_) | Self::Cell(..) | Self::Parameter(_) | Self::Path
        )
    }
    pub fn key(self, form: &UserForm) -> &str {
        match self {
            Self::Scalar(f) => key(f),
            Self::Choose(s) => s.key(),
            Self::Cell(
                Index {
                    field: ExecEnvironment,
                    ..
                },
                Cell::Name,
            ) => "ExecEnvVar.name",
            Self::Cell(
                Index {
                    field: ExecEnvironment,
                    ..
                },
                Cell::Value,
            ) => "ExecEnvVar.value",
            Self::Cell(index, _) => key(index.field),
            Self::Type(_) => "user-exec-mode",
            Self::Add(f, p) => match f {
                ExecArguments => "user-list-add-arg",
                ExecEnvironment => "user-list-add-env",
                ProviderConfig => "user-list-add-provider",
                ImpersonateGroups => "user-list-add-group",
                _ if p.is_none() => "user-list-add-extra",
                _ => "user-list-add-value",
            },
            Self::Up(_) => "user-list-move-up",
            Self::Down(_) => "user-list-move-down",
            Self::Delete(_) => "user-list-remove-row",
            Self::Impersonation => "user-impersonation",
            Self::ExtensionList => key(Extensions),
            Self::Clear(_) => "user-clear-conflict",
            Self::Preset => "user-exec-preset",
            Self::Parameter(i) => &form.presets[form.selection].parameters[i].text_key,
            Self::Propose => "user-exec-preset-review",
            Self::Preview => "user-exec-preview",
            Self::ReviewModes => "user-exec-rebind",
            Self::Info => key(ExecProvideClusterInfo),
            Self::Reveal(..) => "user-reveal",
            Self::Jwt(_) => "user-jwt-open",
            Self::Import(ClientKeyData) => "user-key-import",
            Self::Import(TokenFile) => "user-jwt-select-file",
            Self::Import(_) => "user-cert-import",
            Self::Path => "user-import-path",
            Self::Inspect => "user-credential-embedded",
            Self::Apply => "cluster-apply",
            Self::Cancel => "cluster-cancel",
            Self::Proceed => "cluster-confirm",
            Self::Close => "cluster-back",
        }
    }
}

impl UserForm {
    fn list(&self, field: Field, parent: Option<usize>, rows: &mut Vec<Vec<Control>>) {
        use Control::{Add, Delete, Down, Jwt, Reveal, Type, Up};
        let Some(table) = self.table(field, parent) else {
            return;
        };
        for (row, r) in table.items.iter().enumerate() {
            let i = Index { field, parent, row };
            let mut cells = Vec::new();
            if matches!(field, ProviderConfig | ExecEnvironment)
                || field == ImpersonateExtra && parent.is_none()
            {
                cells.push(Control::Cell(i, Cell::Name));
            }
            if r.extra.is_none() {
                cells.push(Control::Cell(i, Cell::Value));
            }
            if table.exec() {
                cells.push(Type(i));
            }
            if self.can_reveal(field, Some(i)) {
                cells.push(Reveal(field, Some(i)));
            }
            if field == ProviderConfig && self.has_jwt(Some(i)) {
                cells.push(Jwt(Some(i)));
            }
            if r.extra.is_some() {
                rows.push(std::mem::take(&mut cells));
                self.list(field, Some(row), rows);
            }
            if row != 0
                && !matches!(
                    (field, parent),
                    (ProviderConfig, _) | (ImpersonateExtra, None)
                )
            {
                cells.push(Up(i));
            }
            if row + 1 < table.items.len()
                && !matches!(
                    (field, parent),
                    (ProviderConfig, _) | (ImpersonateExtra, None)
                )
            {
                cells.push(Down(i));
            }
            cells.push(Delete(i));
            rows.push(cells);
        }
        let mut group = vec![Add(field, parent)];
        if table.invalid && parent.is_none() {
            group.push(Control::Clear(field));
        }
        rows.push(group);
    }
    pub fn controls(&self) -> Vec<Vec<Control>> {
        use Control::{Clear, Import, Jwt, Path, Reveal, Scalar as S};
        let mut rows = vec![
            vec![S(Name)],
            Section::ALL.into_iter().map(Control::Choose).collect(),
        ];
        let mut scalar = |field| {
            let mut group = vec![S(field)];
            if self.can_reveal(field, None) {
                group.push(Reveal(field, None));
            }
            if field == Token && self.has_jwt(None) {
                group.push(Jwt(None));
            }
            if matches!(field, ClientCertificateData | ClientKeyData | TokenFile) {
                group.push(Import(field));
            }
            rows.push(group);
            if self.importing == Some(field) {
                rows.push(vec![Path]);
            }
        };
        match self.section {
            Section::Token => {
                scalar(Token);
                scalar(TokenFile);
            }
            Section::Certificate => {
                for field in [
                    ClientCertificate,
                    ClientCertificateData,
                    ClientKey,
                    ClientKeyData,
                ] {
                    scalar(field);
                }
                if self.assigned(ClientCertificateData) || self.assigned(ClientKeyData) {
                    rows.push(vec![Control::Inspect]);
                }
            }
            Section::Basic => {
                scalar(Username);
                scalar(Password);
            }
            Section::Exec => {
                rows.push(vec![Control::Preset]);
                if self.presets[self.selection].id != UserPresetIdDto::Custom {
                    rows.extend((0..self.parameters.len()).map(|i| vec![Control::Parameter(i)]));
                    rows.push(vec![Control::Propose]);
                }
                rows.extend(EXEC_FIELDS.into_iter().map(|f| vec![S(f)]));
                rows.push(vec![Control::Info]);
                self.list(ExecArguments, None, &mut rows);
                self.list(ExecEnvironment, None, &mut rows);
                if self.detail.as_ref().is_some_and(|d| d.modes_need_review) {
                    rows.push(vec![Control::ReviewModes]);
                }
                rows.push(vec![Control::Preview, Clear(Exec)]);
            }
            Section::Provider => {
                scalar(ProviderName);
                self.list(ProviderConfig, None, &mut rows);
                rows.push(vec![Clear(Provider)]);
            }
        }
        rows.push(vec![Control::Impersonation]);
        if self.impersonation {
            rows.push(vec![S(Impersonate)]);
            rows.push(vec![S(ImpersonateUid)]);
            self.list(ImpersonateGroups, None, &mut rows);
            self.list(ImpersonateExtra, None, &mut rows);
        }
        rows.push(vec![Control::ExtensionList]);
        rows.push(vec![Control::Apply, Control::Cancel]);
        rows
    }
    fn can_reveal(&self, field: Field, index: Option<Index>) -> bool {
        if let Some(i) = index {
            return self.row(i).is_some_and(|r| {
                matches!(r.value.original, Protected)
                    && !r.value.input.changed
                    && (self.preset.is_none() || field == ProviderConfig)
            });
        }
        matches!(field, Token | Password | ClientKeyData)
            && self
                .slot(field)
                .is_some_and(|s| matches!(s.original, Protected) && !s.input.changed)
    }
    fn has_jwt(&self, index: Option<Index>) -> bool {
        let (input, stored) = match index {
            Some(i) => {
                let Some(r) = self.row(i) else {
                    return false;
                };
                if !matches!(r.name.input.value.as_str(), "id-token" | "refresh-token") {
                    return false;
                }
                (&r.value.input, r.jwt)
            }
            None => {
                let Some(input) = self.input(Token) else {
                    return false;
                };
                (input, self.detail.as_ref().is_some_and(|d| d.token_jwt))
            }
        };
        if input.changed {
            looks_like_jwt(&input.value)
        } else {
            stored
        }
    }
    pub(super) fn focus_field(&mut self, field: Field) {
        match field {
            Token | TokenFile => self.section = Section::Token,
            ClientKey | ClientKeyData | ClientCertificate | ClientCertificateData => {
                self.section = Section::Certificate
            }
            Username | Password => self.section = Section::Basic,
            Exec
            | ExecArguments
            | ExecEnvironment
            | ExecCommand
            | ExecApiVersion
            | ExecInteractiveMode
            | ExecInstallHint
            | ExecProvideClusterInfo => self.section = Section::Exec,
            Provider | ProviderName | ProviderConfig => self.section = Section::Provider,
            Impersonate | ImpersonateUid | ImpersonateGroups | ImpersonateExtra => {
                self.impersonation = true
            }
            _ => {}
        }
        self.focus = match field {
            User => Control::Apply,
            Exec => Control::Scalar(ExecCommand),
            Provider => Control::Scalar(ProviderName),
            ExecProvideClusterInfo => Control::Info,
            Extensions => Control::ExtensionList,
            ExecArguments | ExecEnvironment | ProviderConfig | ImpersonateGroups
            | ImpersonateExtra => Control::Add(field, None),
            _ => Control::Scalar(field),
        };
        self.reveal = true;
    }
    pub fn hint(&self, t: Texts, hovered: Option<Control>) -> &'static str {
        if self.stale {
            return t.help("cluster-stale");
        }
        if let Some(popup) = &self.popup {
            return t.help(popup.title);
        }
        hint(t, hovered.unwrap_or(self.focus).key(self))
    }
    pub fn value(&self, c: Control) -> Option<&Input> {
        match c {
            Control::Scalar(field) => self.input(field),
            Control::Cell(i, cell) => Some(&self.row(i)?.slot(cell).input),
            Control::Path => Some(&self.path),
            Control::Parameter(i) => self.parameters.get(i),
            _ => None,
        }
    }
    pub fn marker(&self, c: Control, t: Texts, patterns: &Patterns) -> Option<String> {
        match c {
            Control::Preset => Some(format!(
                "◀ {} ▶",
                t.label(&self.presets[self.selection].text_key)
            )),
            Control::Parameter(i) => {
                let param = &self.presets[self.selection].parameters[i];
                ((param.secret || param.certificate_data) && !self.parameters[i].value.is_empty())
                    .then(|| MASK.into())
            }
            Control::Type(i) => Some(
                t.label(match self.row(i)?.mode {
                    Mode::Automatic => "user-exec-mode-automatic",
                    Mode::Text => "user-exec-mode-text",
                    Mode::Secret => "user-exec-mode-secret",
                })
                .into(),
            ),
            Control::Cell(i, Cell::Value) => self.masked(i, patterns, false),
            Control::Info => Some(
                t.label(match self.info_value() {
                    None => "cluster-unset",
                    Some(true) => "cluster-on",
                    Some(false) => "cluster-off",
                })
                .into(),
            ),
            Control::Scalar(f) => {
                let slot = self.slot(f)?;
                if !slot.input.changed && matches!(slot.original, Invalid) {
                    return Some(t.label("cluster-invalid").into());
                }
                if slot.assigned()
                    && (matches!(f, Token | Password | ClientKeyData | ClientCertificateData)
                        || matches!(slot.original, Protected))
                {
                    return Some(MASK.into());
                }
                if slot.input.changed && slot.input.value.is_empty() {
                    return Some(t.label("cluster-clear").into());
                }
                None
            }
            _ => None,
        }
    }
}
