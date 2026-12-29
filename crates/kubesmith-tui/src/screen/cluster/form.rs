//! Keep the active input separate until the user accepts its side effects.

use super::*;
use kubesmith_core::{cluster_editor::MAX_PEM_BYTES, schema};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(in crate::screen) enum Control {
    Field(Field),
    Verify,
    RemoveCa,
    Import,
    ImportPath,
    Apply,
    Cancel,
}

impl Control {
    pub fn key(self) -> &'static str {
        match self {
            Self::Field(field) => match field {
                Name => "NamedCluster.name",
                Server => "Cluster.server",
                TlsServerName => "Cluster.tls-server-name",
                Skip => "Cluster.insecure-skip-tls-verify",
                Path => "Cluster.certificate-authority",
                Data => "Cluster.certificate-authority-data",
                ProxyUrl => "Cluster.proxy-url",
                DisableCompression => "Cluster.disable-compression",
                Cluster => "cluster-edit",
            },
            Self::Verify => "cluster-disable-skip",
            Self::RemoveCa => "cluster-remove-ca",
            Self::Import => "cluster-ca-import",
            Self::ImportPath => "cluster-ca-import-path",
            Self::Apply => "cluster-apply",
            Self::Cancel => "cluster-cancel",
        }
    }

    pub fn title(self, texts: Texts) -> &'static str {
        schema::help(self.key(), texts.0)
            .map_or_else(|| texts.label(self.key()), |help| &help.title)
    }

    pub fn hint(self, texts: Texts) -> &'static str {
        schema::help(self.key(), texts.0).map_or_else(|| texts.help(self.key()), |help| &help.hint)
    }

    pub fn text(self) -> bool {
        matches!(
            self,
            Self::Field(Name | Server | TlsServerName | Path | Data | ProxyUrl) | Self::ImportPath
        )
    }

    pub fn limit(self) -> u64 {
        match self {
            Self::Field(Data) => (MAX_PEM_BYTES / 3 * 4) as u64,
            _ => 8 * 1024 * 1024,
        }
    }
}

pub(in crate::screen) struct Form {
    pub subject: FileSubjectDto,
    pub detail: Option<ClusterDetailDto>,
    pub draft: ClusterDraftDto,
    pub focus: Control,
    pub input: Option<actions::Field>,
    pub error: Option<String>,
    pub stale: bool,
    pub scroll: Help,
    pub reveal: bool,
}

impl Form {
    pub(super) fn new(subject: FileSubjectDto, detail: Option<ClusterDetailDto>) -> Self {
        let mut form = Self {
            subject,
            detail,
            draft: ClusterDraftDto::default(),
            focus: Control::Field(Name),
            input: None,
            error: None,
            stale: false,
            scroll: Help::default(),
            reveal: true,
        };
        form.focus(Control::Field(Name));
        form
    }

    pub fn modified(&self) -> bool {
        self.input
            .as_ref()
            .is_some_and(|input| input.changed || input.overflow)
            || self.draft != ClusterDraftDto::default()
    }

    pub fn controls(&self) -> Vec<Control> {
        use Control::Field as F;
        let mut controls = vec![F(Name), F(Server), F(TlsServerName), F(Skip)];
        if self.enabled(Skip) && (self.present(Path) || self.present(Data)) {
            controls.extend([Control::Verify, Control::RemoveCa]);
        }
        controls.extend([F(Path), F(Data), Control::Import]);
        if self.focus == Control::ImportPath {
            controls.push(Control::ImportPath);
        }
        controls.extend([
            F(ProxyUrl),
            F(DisableCompression),
            Control::Apply,
            Control::Cancel,
        ]);
        controls
    }

    pub(super) fn adjacent(&self, forward: bool) -> Control {
        let controls = self.controls();
        let index = controls
            .iter()
            .position(|c| *c == self.focus)
            .unwrap_or_default();
        controls[(index + if forward { 1 } else { controls.len() - 1 }) % controls.len()]
    }

    pub(super) fn focus(&mut self, control: Control) {
        self.focus = control;
        self.reveal = true;
        self.input = control.text().then(|| {
            let text = match control {
                Control::Field(field) => self.text(field).unwrap_or_default(),
                _ => "",
            };
            actions::Field::new(control.key(), text.to_owned())
        });
    }

    pub fn text(&self, field: Field) -> Option<&str> {
        let original = self.detail.as_ref();
        let (change, value) = match field {
            Name => (&self.draft.name, original.map(|d| &d.name)),
            Server => (&self.draft.server, original.map(|d| &d.server)),
            TlsServerName => (
                &self.draft.tls_server_name,
                original.map(|d| &d.tls_server_name),
            ),
            Path => (
                &self.draft.certificate_authority,
                original.map(|d| &d.certificate_authority),
            ),
            ProxyUrl => (&self.draft.proxy_url, original.map(|d| &d.proxy_url)),
            Data => {
                return match &self.draft.certificate_authority_data {
                    Set {
                        value: ClusterBundleDto::Base64 { value },
                    } => Some(value),
                    _ => None,
                };
            }
            _ => return None,
        };
        match (change, value) {
            (Set { value }, _) | (Keep {}, Some(Present { value })) => Some(value),
            _ => None,
        }
    }

    pub fn state(&self, field: Field) -> &'static str {
        let d = self.detail.as_ref();
        match field {
            Name => state(&self.draft.name, d.map(|d| &d.name)),
            Server => state(&self.draft.server, d.map(|d| &d.server)),
            TlsServerName => state(&self.draft.tls_server_name, d.map(|d| &d.tls_server_name)),
            Path => state(
                &self.draft.certificate_authority,
                d.map(|d| &d.certificate_authority),
            ),
            ProxyUrl => state(&self.draft.proxy_url, d.map(|d| &d.proxy_url)),
            Data => state(
                &self.draft.certificate_authority_data,
                d.map(|d| &d.certificate_authority_data),
            ),
            Skip => state(
                &self.draft.insecure_skip_tls_verify,
                d.map(|d| &d.insecure_skip_tls_verify),
            ),
            DisableCompression => state(
                &self.draft.disable_compression,
                d.map(|d| &d.disable_compression),
            ),
            Cluster => "cluster-unset",
        }
    }

    pub fn present(&self, field: Field) -> bool {
        self.state(field) != "cluster-unset" && self.text(field) != Some("")
    }

    pub fn enabled(&self, field: Field) -> bool {
        let (change, value) = if field == Skip {
            (
                &self.draft.insecure_skip_tls_verify,
                self.detail.as_ref().map(|d| &d.insecure_skip_tls_verify),
            )
        } else {
            (
                &self.draft.disable_compression,
                self.detail.as_ref().map(|d| &d.disable_compression),
            )
        };
        matches!(
            (change, value),
            (Set { value: true }, _) | (Keep {}, Some(Present { value: true }))
        )
    }

    pub fn warn(&self, field: Field) -> bool {
        if self.focus == Control::Field(field)
            && let Some(input) = &self.input
            && input.changed
        {
            return input.value.contains(['?', '#']);
        }
        self.text(field).map_or_else(
            || {
                self.state(field) == "cluster-protected"
                    && self.detail.as_ref().is_some_and(|d| {
                        if field == Server {
                            d.server_query_or_fragment
                        } else {
                            d.proxy_query_or_fragment
                        }
                    })
            },
            |text| text.contains(['?', '#']),
        )
    }

    pub(super) fn apply_args(
        &self,
        confirmation: Option<ClusterConfirmationDto>,
    ) -> ClusterApplyArgs {
        ClusterApplyArgs {
            subject: self.subject.clone(),
            target: self.detail.as_ref().map_or(ClusterTargetDto::New {}, |d| {
                ClusterTargetDto::Existing {
                    entry: d.entry.clone(),
                }
            }),
            draft: self.draft.clone(),
            confirmation,
        }
    }
}

fn state<T, U>(change: &ClusterChange<T>, value: Option<&ClusterValue<U>>) -> &'static str {
    match (change, value) {
        (Set { .. }, _) => "cluster-replace",
        (Keep {}, Some(Protected)) => "cluster-protected",
        (Keep {}, Some(Invalid)) => "cluster-invalid",
        (Keep {}, Some(Present { .. })) => "cluster-keep",
        _ => "cluster-unset",
    }
}

pub(super) enum Edit {
    Text(Field, String),
    Pem(String),
    Toggle(Field),
    RemoveCa,
    Clear(Field),
    Restore(Field),
}

impl Edit {
    pub fn effects(&self, form: &Form) -> Vec<Field> {
        let mut effects = vec![];
        let mut lose = |field| {
            if form.present(field) {
                effects.push(field);
            }
        };
        match self {
            Self::Toggle(Skip) if !form.enabled(Skip) => {
                lose(Path);
                lose(Data);
            }
            Self::Toggle(Skip) if form.present(Path) || form.present(Data) => lose(Skip),
            Self::RemoveCa => {
                lose(Path);
                lose(Data);
            }
            Self::Text(Path | Data, _) | Self::Pem(_) => {
                if form.enabled(Skip) {
                    lose(Skip);
                }
                if !matches!(self, Self::Text(Path, _)) {
                    lose(Path);
                }
                lose(Data);
            }
            Self::Text(field, _) | Self::Clear(field)
                if matches!(field, Path | Data) || form.state(*field) == "cluster-protected" =>
            {
                lose(*field)
            }
            Self::Clear(Skip)
                if form.enabled(Skip) && (form.present(Path) || form.present(Data)) =>
            {
                lose(Skip)
            }
            _ => {}
        }
        effects
    }

    pub fn commit(self, form: &mut Form, effects: &[Field]) {
        let toggle = match self {
            Self::Toggle(field) => !form.enabled(field),
            _ => false,
        };
        let d = &mut form.draft;
        for field in effects {
            match field {
                Path => d.certificate_authority = Remove {},
                Data => d.certificate_authority_data = Remove {},
                Skip => d.insecure_skip_tls_verify = Set { value: false },
                _ => {}
            }
        }
        match self {
            Self::Text(Data, value) => {
                d.certificate_authority_data = Set {
                    value: ClusterBundleDto::Base64 { value },
                }
            }
            Self::Pem(value) => {
                d.certificate_authority_data = Set {
                    value: ClusterBundleDto::Pem { value },
                }
            }
            Self::Text(field, value) => set_text(d, field, Set { value }),
            Self::Toggle(Skip) => d.insecure_skip_tls_verify = Set { value: toggle },
            Self::Toggle(_) => d.disable_compression = Set { value: toggle },
            Self::Clear(field) | Self::Restore(field) => {
                let clear = matches!(self, Self::Clear(_));
                match field {
                    Skip => d.insecure_skip_tls_verify = clear_or_keep(clear),
                    DisableCompression => d.disable_compression = clear_or_keep(clear),
                    Data => d.certificate_authority_data = clear_or_keep(clear),
                    _ => set_text(d, field, clear_or_keep(clear)),
                }
            }
            Self::RemoveCa => {}
        }
        form.error = None;
    }
}

fn clear_or_keep<T>(clear: bool) -> ClusterChange<T> {
    if clear { Remove {} } else { Keep {} }
}

fn set_text(d: &mut ClusterDraftDto, field: Field, change: ClusterChange<String>) {
    match field {
        Name => d.name = change,
        Server => d.server = change,
        TlsServerName => d.tls_server_name = change,
        Path => d.certificate_authority = change,
        ProxyUrl => d.proxy_url = change,
        _ => {}
    }
}
