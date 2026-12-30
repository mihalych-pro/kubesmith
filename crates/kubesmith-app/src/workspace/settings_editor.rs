//! Host-owned settings drafts and revision admission.

use std::fmt;

use kubesmith_core::settings::{Change, Draft, Key, Loaded, SearchError, Value, ValueProblem};

use super::Workspace;

/// Opaque revision of the settings editor state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct SettingsRevision(u64);

impl SettingsRevision {
    pub fn value(self) -> u64 {
        self.0
    }
    pub(super) fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    pub(crate) fn from_value(value: u64) -> Self {
        Self(value)
    }
}

/// A validated edit to one settings key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsEditorRequest {
    Detail,
    Set {
        revision: SettingsRevision,
        key: Key,
        value: Value,
    },
    Reset {
        revision: SettingsRevision,
        key: Key,
    },
    Revert {
        revision: SettingsRevision,
        key: Key,
    },
    Preview {
        revision: SettingsRevision,
    },
    Apply {
        revision: SettingsRevision,
    },
    Cancel {
        revision: SettingsRevision,
    },
    Reload {
        revision: SettingsRevision,
    },
}

/// The current editor state without exposing mutable settings internals.
#[derive(Clone)]
pub struct SettingsEditorResponse {
    pub revision: SettingsRevision,
    pub settings: Loaded,
    pub changes: Vec<Change>,
    pub preview: Option<String>,
}

impl fmt::Debug for SettingsEditorResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SettingsEditorResponse")
            .field("revision", &self.revision)
            .field("changes", &self.changes.len())
            .field("preview", &self.preview.as_ref().map(String::len))
            .finish()
    }
}

/// Safe failures from settings draft admission and persistence.
#[derive(Debug)]
pub enum SettingsEditorError {
    Stale { current: SettingsRevision },
    Invalid(ValueProblem),
    Save(kubesmith_core::settings::SaveError),
    Reload(SearchError),
}

impl fmt::Display for SettingsEditorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale { current } => {
                write!(formatter, "settings revision {} is stale", current.0)
            }
            Self::Invalid(problem) => problem.fmt(formatter),
            Self::Save(error) => error.fmt(formatter),
            Self::Reload(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for SettingsEditorError {}

fn detail(workspace: &Workspace, preview: Option<String>) -> SettingsEditorResponse {
    SettingsEditorResponse {
        revision: workspace.settings_revision,
        settings: workspace.settings.clone(),
        changes: workspace
            .settings_draft
            .as_ref()
            .map_or_else(Vec::new, Draft::changes),
        preview,
    }
}

fn check_revision(
    workspace: &Workspace,
    revision: SettingsRevision,
) -> Result<(), SettingsEditorError> {
    if revision == workspace.settings_revision {
        Ok(())
    } else {
        Err(SettingsEditorError::Stale {
            current: workspace.settings_revision,
        })
    }
}

fn draft(workspace: &mut Workspace) -> &mut Draft {
    workspace
        .settings_draft
        .get_or_insert_with(|| Draft::new(workspace.settings.clone()))
}

fn changed(workspace: &mut Workspace, before: Vec<Change>) {
    let after = workspace
        .settings_draft
        .as_ref()
        .map_or_else(Vec::new, Draft::changes);
    if before != after {
        workspace.settings_revision = workspace.settings_revision.next();
    }
}

pub(super) fn edit(
    workspace: &mut Workspace,
    request: SettingsEditorRequest,
) -> Result<SettingsEditorResponse, SettingsEditorError> {
    match request {
        SettingsEditorRequest::Detail => Ok(detail(workspace, None)),
        SettingsEditorRequest::Set {
            revision,
            key,
            value,
        } => {
            check_revision(workspace, revision)?;
            let before = workspace
                .settings_draft
                .as_ref()
                .map_or_else(Vec::new, Draft::changes);
            draft(workspace)
                .set(key, value)
                .map_err(SettingsEditorError::Invalid)?;
            changed(workspace, before);
            Ok(detail(workspace, None))
        }
        SettingsEditorRequest::Reset { revision, key } => {
            check_revision(workspace, revision)?;
            let before = workspace
                .settings_draft
                .as_ref()
                .map_or_else(Vec::new, Draft::changes);
            draft(workspace).reset(key);
            changed(workspace, before);
            Ok(detail(workspace, None))
        }
        SettingsEditorRequest::Revert { revision, key } => {
            check_revision(workspace, revision)?;
            let before = workspace
                .settings_draft
                .as_ref()
                .map_or_else(Vec::new, Draft::changes);
            if let Some(draft) = workspace.settings_draft.as_mut() {
                draft.revert(key);
            }
            changed(workspace, before);
            Ok(detail(workspace, None))
        }
        SettingsEditorRequest::Preview { revision } => {
            check_revision(workspace, revision)?;
            let preview = match workspace.settings_draft.as_ref() {
                Some(draft) => draft.preview(),
                None => Draft::new(workspace.settings.clone()).preview(),
            }
            .map_err(SettingsEditorError::Save)?;
            Ok(detail(workspace, Some(preview)))
        }
        SettingsEditorRequest::Apply { revision } => {
            check_revision(workspace, revision)?;
            let Some(draft) = workspace.settings_draft.take() else {
                return Ok(detail(workspace, None));
            };
            if draft.is_empty() {
                return Ok(detail(workspace, None));
            }
            let loaded = match draft.save() {
                Ok(loaded) => loaded,
                Err(error) => {
                    workspace.settings_draft = Some(draft);
                    return Err(SettingsEditorError::Save(error));
                }
            };
            workspace.settings = loaded;
            workspace.options = workspace.settings.scan_options();
            workspace.settings_revision = workspace.settings_revision.next();
            Ok(detail(workspace, None))
        }
        SettingsEditorRequest::Cancel { revision } => {
            check_revision(workspace, revision)?;
            workspace.settings_draft = None;
            workspace.settings_revision = workspace.settings_revision.next();
            Ok(detail(workspace, None))
        }
        SettingsEditorRequest::Reload { revision } => {
            check_revision(workspace, revision)?;
            let loaded = workspace
                .settings
                .reload()
                .map_err(SettingsEditorError::Reload)?;
            if let Some(draft) = workspace.settings_draft.as_mut() {
                draft.rebase(loaded.clone());
            }
            workspace.settings = loaded;
            workspace.options = workspace.settings.scan_options();
            workspace.settings_revision = workspace.settings_revision.next();
            Ok(detail(workspace, None))
        }
    }
}
