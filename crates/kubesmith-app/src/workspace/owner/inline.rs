//! A synchronous owner for a browser tab. It has no worker or file inputs.

use super::*;
use kubesmith_core::settings::SaveError;
use std::sync::PoisonError;

pub(super) const BROWSER_PROGRESS: StartupProgress = StartupProgress {
    attempted: Some(0),
    remaining: Some(0),
    reconciliation_pending: false,
};

pub(super) fn publish(workspace: &Workspace, cache: &WorkspaceCache) {
    cache.publish(WorkspaceSnapshot {
        cursor: Cursor::default(),
        startup: workspace.startup_state(),
        progress: BROWSER_PROGRESS,
        monitor: MonitorState::Off,
        settings: Some(SettingsSummary {
            system_language: workspace.system_language,
            ..SettingsSummary::new(&workspace.settings)
        }),
        projection: workspace.project(),
    });
}

/// The tab supplies a clock for each call and owns its encrypted persistence.
pub struct BrowserOwner {
    state: Arc<Mutex<Workspace>>,
    cache: WorkspaceCache,
    control: Arc<Control>,
}

impl BrowserOwner {
    pub fn new(toml: String, history_limit: usize) -> Result<Self, SaveError> {
        let workspace = Workspace::browser_empty(Loaded::in_memory(toml)?, history_limit);
        let cache = WorkspaceCache::new(WorkspaceSnapshot::initializing(
            workspace.id,
            workspace.mode,
        ));
        publish(&workspace, &cache);
        Ok(Self {
            state: Arc::new(Mutex::new(workspace)),
            cache,
            control: Arc::new(Control::default()),
        })
    }

    /// Use the tab locale only when the user selected the system language.
    pub fn set_system_language(&self, language: Language) {
        let mut workspace = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if workspace.system_language != language {
            workspace.system_language = language;
            publish(&workspace, &self.cache);
        }
    }

    pub fn submission(&self, now: UnixTime) -> WorkspaceSubmission {
        WorkspaceSubmission {
            control: self.control.clone(),
            cache: self.cache.clone(),
            endpoint: Endpoint::Inline(self.state.clone(), now),
        }
    }

    /// Export only on an explicit request to save the encrypted vault.
    pub fn vault_documents(&self) -> Vec<(String, String)> {
        let workspace = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        workspace
            .documents
            .iter()
            .map(|doc| {
                let text = match &doc.content {
                    document::Content::Parsed { history, .. } => {
                        history.model().document().render()
                    }
                    document::Content::Invalid { text, .. } => text.clone(),
                };
                (doc.display_name.clone(), text)
            })
            .collect()
    }

    pub fn vault_settings(&self) -> String {
        let workspace = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        workspace.settings.user_text().unwrap_or_default().into()
    }

    pub fn restore_settings(&self, toml: String) -> Result<(), SaveError> {
        let loaded = Loaded::in_memory(toml)?;
        let mut workspace = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        workspace.settings = loaded;
        workspace.options = workspace.settings.scan_options();
        workspace.settings_draft = None;
        workspace.settings_revision = workspace.settings_revision.next();
        publish(&workspace, &self.cache);
        Ok(())
    }
}
