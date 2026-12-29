use kubesmith_app::workspace::{
    ExternalState, FileRow, LoadState, MonitorFailure, MonitorState, RowId, StartupFailure,
    StartupState, UnavailableReason, VerificationFailure, WorkspaceProjection,
};
use kubesmith_core::discovery::{Class, NotKubeconfigReason, ReadProblem, WatchErrorKind};
use kubesmith_core::i18n::{self, Language};

#[derive(Clone, Copy)]
pub(super) struct Texts(pub(super) Language);

impl Texts {
    pub(super) fn label(self, key: &str) -> &'static str {
        self.shared(key, "label")
    }

    pub(super) fn help(self, key: &str) -> &'static str {
        self.shared(key, "help")
    }

    fn shared(self, key: &str, field: &str) -> &'static str {
        i18n::text(i18n::ui::AREA, key, self.0)
            .and_then(|entry| entry.field(field))
            .unwrap_or_default()
    }

    pub(super) fn native(self, key: &str) -> &'static str {
        i18n::text("tui", key, self.0)
            .and_then(|entry| entry.field("message"))
            .unwrap_or_default()
    }

    pub(super) fn count(self, key: &str, value: Option<usize>) -> String {
        match value {
            Some(value) => self.named(key, "count", &value.to_string()),
            None => self.named(key, "count", self.label("unavailable")),
        }
    }

    pub(super) fn named(self, key: &str, name: &str, value: &str) -> String {
        i18n::interpolate(self.label(key), &[(name, value)])
    }

    pub(super) fn external(self, state: ExternalState) -> Option<String> {
        let key = match state {
            ExternalState::NotTracked => return None,
            ExternalState::Unverified => "external-unverified",
            ExternalState::Unchanged => "external-unchanged",
            ExternalState::Changed => "external-changed",
            ExternalState::Missing => "external-missing",
            ExternalState::Unknown(reason) => {
                return Some(self.named(
                    "external-unknown",
                    "reason",
                    self.label(verification(reason)),
                ));
            }
        };
        Some(self.label(key).into())
    }

    pub(super) fn file_status(self, row: &FileRow, projection: &WorkspaceProjection) -> String {
        let source = row
            .primary_source
            .and_then(|id| projection.sources.iter().find(|source| source.id == id));
        let (load, detail) = match row.id {
            RowId::Document(id) => {
                let detail = projection.document(id).and_then(|document| {
                    if document.syntax_error.is_some() {
                        Some("file-invalid-yaml")
                    } else {
                        classification(&document.loaded_class)
                    }
                });
                ("load-loaded", detail)
            }
            RowId::Source(_) => {
                match source.map(|source| (&source.load_state, &source.observed_class)) {
                    Some((LoadState::Pending, class)) => ("load-pending", classification(class)),
                    Some((LoadState::Unavailable(UnavailableReason::Closed), _)) => {
                        ("load-closed", None)
                    }
                    Some((LoadState::Unavailable(UnavailableReason::Content(class)), _)) => {
                        ("load-unavailable", classification(class))
                    }
                    Some((LoadState::Loaded, class)) => ("load-loaded", classification(class)),
                    None => ("load-unavailable", None),
                }
            }
        };
        let observed = source.and_then(|source| classification(&source.observed_class));
        [
            Some(load),
            detail,
            observed.filter(|key| detail != Some(*key)),
        ]
        .into_iter()
        .flatten()
        .map(|key| self.label(key))
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

pub(super) fn literal(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                '�'
            } else {
                character
            }
        })
        .collect()
}

fn classification(class: &Class) -> Option<&'static str> {
    Some(match class {
        Class::Kubeconfig => return None,
        Class::Empty => "file-empty",
        Class::NotKubeconfig(NotKubeconfigReason::NotUtf8) => "reason-not-utf8",
        Class::NotKubeconfig(_) => "file-not-kubeconfig",
        Class::YamlError(_) => "file-invalid-yaml",
        Class::TooLarge => "reason-too-large",
        Class::Unreadable(reason) => match reason {
            ReadProblem::NotFound => "reason-not-found",
            ReadProblem::PermissionDenied => "reason-permission-denied",
            ReadProblem::NotAFile => "reason-not-file",
            ReadProblem::Other(_) => "file-unreadable",
        },
    })
}

fn verification(reason: VerificationFailure) -> &'static str {
    match reason {
        VerificationFailure::PermissionDenied => "reason-permission-denied",
        VerificationFailure::TooLarge => "reason-too-large",
        VerificationFailure::IsDirectory => "reason-directory",
        VerificationFailure::NotRegularFile => "reason-not-file",
        VerificationFailure::NotUtf8 => "reason-not-utf8",
        VerificationFailure::Io => "reason-io",
    }
}

pub(super) fn startup(state: StartupState) -> (&'static str, Option<&'static str>) {
    let (label, reason) = match state {
        StartupState::Initializing => ("startup-initializing", None),
        StartupState::Loading => ("startup-loading", None),
        StartupState::AwaitingReconciliation => ("monitor-reconciling", None),
        StartupState::Ready | StartupState::BrowserEmpty => ("startup-ready", None),
        StartupState::Incomplete(reason) => (
            "startup-incomplete",
            Some(match reason {
                StartupFailure::Cancelled => "work-cancelled",
                StartupFailure::Stopped => "work-stopped",
                StartupFailure::Preparation => "startup-preparation-failed",
                StartupFailure::IdentityLimit => "startup-identity-limit",
            }),
        ),
    };
    (label, reason)
}

pub(super) fn monitor(state: MonitorState) -> (&'static str, Option<&'static str>) {
    match state {
        MonitorState::Off => ("monitor-off", None),
        MonitorState::Reconciling { .. } => ("monitor-reconciling", None),
        MonitorState::Ready { .. } => ("monitor-ready", None),
        MonitorState::Degraded { reason, .. } => (
            "monitor-degraded",
            Some(match reason {
                MonitorFailure::Watch(WatchErrorKind::TooManyWatches) => "monitor-watch-limit",
                MonitorFailure::Watch(_) => "monitor-watch-failed",
                MonitorFailure::Verification => "monitor-verification-failed",
                MonitorFailure::Disconnected => "monitor-disconnected",
                MonitorFailure::Cancelled => "work-cancelled",
                MonitorFailure::Stopped => "work-stopped",
            }),
        ),
    }
}
