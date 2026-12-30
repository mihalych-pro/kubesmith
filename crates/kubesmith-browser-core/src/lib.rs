//! Browser-only command transport. The tab owns the workspace and clock.

use kubesmith_app::{AppError, AppErrorKind, commands::*, workspace::BrowserOwner};
use kubesmith_core::i18n::Language;
use kubesmith_core::inspect::time::UnixTime;
use serde::{Deserialize, Serialize};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct BrowserWorkspace {
    owner: BrowserOwner,
}

#[derive(Deserialize)]
struct Upload {
    text: String,
    #[serde(flatten)]
    args: BrowserUploadArgs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Restore {
    toml: String,
}

#[derive(Serialize)]
struct Attachment {
    filename: String,
    text: String,
}

#[derive(Serialize)]
struct VaultDocument {
    name: String,
    text: String,
}

#[derive(Serialize)]
struct Success<T> {
    ok: T,
}

#[derive(Serialize)]
struct Failure {
    error: AppError,
}

fn reply(ok: impl Serialize) -> Result<String, AppError> {
    serde_json::to_string(&Success { ok })
        .map_err(|_| AppError::new(AppErrorKind::Internal, "Invalid command result"))
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl BrowserWorkspace {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new(settings_toml: Option<String>) -> Result<Self, String> {
        BrowserOwner::new(settings_toml.unwrap_or_default(), 100)
            .map(|owner| Self { owner })
            .map_err(|_| "Invalid browser settings".to_owned())
    }

    /// Read the primary language subtag. Keep the requested setting unchanged.
    pub fn set_system_language(&self, language: &str) {
        let code = language.split_once('-').map_or(language, |(code, _)| code);
        self.owner
            .set_system_language(code.parse().unwrap_or(Language::En));
    }

    /// The caller sets the time for validation and certificate inspection.
    pub fn call(&self, command: &str, args_json: &str, now_seconds: f64) -> String {
        self.dispatch(command, args_json, now_seconds)
            .unwrap_or_else(|error| {
                serde_json::to_string(&Failure { error }).unwrap_or_else(|_| {
                    r#"{"error":{"kind":"internal","message":"Invalid command result"}}"#.to_owned()
                })
            })
    }
}

impl BrowserWorkspace {
    fn dispatch(&self, command: &str, args: &str, seconds: f64) -> Result<String, AppError> {
        let submission = self.owner.submission(UnixTime(seconds as i64));
        let reads = WorkspaceReadContext::new(submission.cache(), WorkspaceReadScope::Browser);
        let transfers = BrowserTransferContext::new(submission.clone())?;
        let invalid = || browser_transfer_invalid_input(&transfers);
        if !seconds.is_finite() {
            return Err(invalid());
        }
        let shape: serde_json::Value = serde_json::from_str(args).map_err(|_| invalid())?;
        let named = match command.split('/').next() {
            Some("cluster") => cluster_named(&shape),
            Some("user") => user_named(&shape),
            Some("context") => context_named(&shape),
            Some("yaml") => yaml_named(&shape),
            _ => browser_transfer_named(&shape),
        };
        if !shape.is_object() || !named {
            return Err(invalid());
        }
        drop(shape);
        let cluster = ClusterContext::browser(&transfers);
        let user = UserContext::browser(&transfers);
        let context = ContextEditorContext::browser(&transfers);
        let yaml = YamlEditorContext::browser(&transfers);
        let settings = SettingsContext::new(submission);

        // Submit once. The inline owner has already published the reply.
        macro_rules! invoke {
            ($function:ident, $context:ident, $invalid:expr) => {{
                let input = serde_json::from_str(args).map_err(|_| $invalid)?;
                reply($function(&$context, input)?.wait()?)
            }};
        }

        match command {
            "snapshot" => reply(workspace_snapshot(&reads)?),
            "changes" => reply(workspace_changes(
                &reads,
                serde_json::from_str(args).map_err(|_| workspace_changes_invalid_input(&reads))?,
            )?),
            "upload" => {
                let Upload { args, text } = serde_json::from_str(args).map_err(|_| invalid())?;
                reply(browser_upload(&transfers, args, text.into_bytes())?)
            }
            "remove" => reply(browser_remove(
                &transfers,
                serde_json::from_str(args).map_err(|_| invalid())?,
            )?),
            "download" => {
                let input = serde_json::from_str(args).map_err(|_| invalid())?;
                match browser_download(&transfers, input)? {
                    BrowserDownload::Review(review) => reply(review),
                    BrowserDownload::Attachment { filename, bytes } => reply(Attachment {
                        filename,
                        text: String::from_utf8(bytes)
                            .map_err(|_| browser_transfer_failed(&transfers))?,
                    }),
                }
            }
            "dump" => reply(
                self.owner
                    .vault_documents()
                    .into_iter()
                    .map(|(name, text)| VaultDocument { name, text })
                    .collect::<Vec<_>>(),
            ),
            "settings/dump" => reply(self.owner.vault_settings()),
            "settings/restore" => {
                let Restore { toml } =
                    serde_json::from_str(args).map_err(|_| settings.invalid_input())?;
                self.owner
                    .restore_settings(toml)
                    .map_err(|_| settings.invalid_input())?;
                reply(settings.detail()?.wait()?)
            }
            "settings/detail" => reply(settings.detail()?.wait()?),
            "user/presets" => reply(user_preset_catalog()),
            "settings/set" => invoke!(settings_set, settings, settings.invalid_input()),
            "settings/reset" => invoke!(settings_reset, settings, settings.invalid_input()),
            "settings/revert" => invoke!(settings_revert, settings, settings.invalid_input()),
            "settings/preview" => invoke!(settings_preview, settings, settings.invalid_input()),
            "settings/apply" => invoke!(settings_apply, settings, settings.invalid_input()),
            "settings/cancel" => invoke!(settings_cancel, settings, settings.invalid_input()),
            "settings/reload" => invoke!(settings_reload, settings, settings.invalid_input()),
            "cluster/detail" => invoke!(cluster_detail, cluster, cluster_invalid_input(&cluster)),
            "cluster/apply" => invoke!(cluster_apply, cluster, cluster_invalid_input(&cluster)),
            "cluster/undo" => invoke!(cluster_undo, cluster, cluster_invalid_input(&cluster)),
            "cluster/redo" => invoke!(cluster_redo, cluster, cluster_invalid_input(&cluster)),
            "user/detail" => invoke!(user_detail, user, user_invalid_input(&user)),
            "user/apply" => invoke!(user_apply, user, user_invalid_input(&user)),
            "user/inspect" => invoke!(user_inspect, user, user_invalid_input(&user)),
            "user/reveal" => invoke!(user_reveal, user, user_invalid_input(&user)),
            "user/preset" => invoke!(user_preset, user, user_invalid_input(&user)),
            "context/detail" => invoke!(context_detail, context, context_invalid_input(&context)),
            "context/links" => invoke!(context_links, context, context_invalid_input(&context)),
            "context/apply" => invoke!(context_apply, context, context_invalid_input(&context)),
            "context/set_current" => invoke!(
                context_set_current,
                context,
                context_invalid_input(&context)
            ),
            "context/undo" => invoke!(context_undo, context, context_invalid_input(&context)),
            "context/redo" => invoke!(context_redo, context, context_invalid_input(&context)),
            "context/suggest_name" => invoke!(
                context_suggest_name,
                context,
                context_invalid_input(&context)
            ),
            "yaml/view" => invoke!(yaml_view, yaml, yaml_invalid_input(&yaml)),
            "yaml/problems" => invoke!(yaml_problems, yaml, yaml_invalid_input(&yaml)),
            "yaml/review" => invoke!(yaml_review, yaml, yaml_invalid_input(&yaml)),
            "yaml/apply" => invoke!(yaml_apply, yaml, yaml_invalid_input(&yaml)),
            "yaml/quick_fix" => invoke!(yaml_quick_fix, yaml, yaml_invalid_input(&yaml)),
            "yaml/undo" => invoke!(yaml_undo, yaml, yaml_invalid_input(&yaml)),
            "yaml/redo" => invoke!(yaml_redo, yaml, yaml_invalid_input(&yaml)),
            _ => Err(invalid()),
        }
    }
}

#[cfg(test)]
mod tests;
