use super::*;
use crate::commands::{
    LanguageDto, SettingsContext, SettingsKeyDto, SettingsSetArgs, SettingsValueDto, settings_set,
};
use crate::workspace::{SettingsEditorError, SettingsEditorRequest};
use kubesmith_core::settings::{Key, LanguageSetting, Overrides, ThemeMode, Value};

fn loaded(folder: &Folder, text: &str) -> kubesmith_core::settings::Loaded {
    let path = folder.write("user.toml", text);
    kubesmith_core::settings::load(&folder.env(), Overrides::default().with_config(path)).unwrap()
}

#[test]
fn settings_draft_validates_preview_cancel_and_stale_revisions() {
    let folder = Folder::new();
    let mut workspace =
        Workspace::browser_empty(loaded(&folder, "[general]\nlanguage = 'en'\n"), 10);
    let detail = workspace
        .settings_editor(SettingsEditorRequest::Detail)
        .unwrap();
    assert_eq!(detail.revision.value(), 0);
    assert!(detail.changes.is_empty());

    let changed = workspace
        .settings_editor(SettingsEditorRequest::Set {
            revision: detail.revision,
            key: Key::Language,
            value: Value::Language(LanguageSetting::Fixed(kubesmith_core::schema::Language::Ru)),
        })
        .unwrap();
    assert_eq!(changed.changes.len(), 1);
    assert_eq!(
        changed.settings.language().value,
        LanguageSetting::Fixed(kubesmith_core::schema::Language::En)
    );
    let preview = workspace
        .settings_editor(SettingsEditorRequest::Preview {
            revision: changed.revision,
        })
        .unwrap();
    assert!(preview.preview.unwrap().contains("language"));

    let invalid = workspace.settings_editor(SettingsEditorRequest::Set {
        revision: changed.revision,
        key: Key::MaxDepth,
        value: Value::Count(0),
    });
    assert!(matches!(invalid, Err(SettingsEditorError::Invalid(_))));
    let stale = workspace.settings_editor(SettingsEditorRequest::Cancel {
        revision: detail.revision,
    });
    assert!(matches!(stale, Err(SettingsEditorError::Stale { .. })));

    let cancelled = workspace
        .settings_editor(SettingsEditorRequest::Cancel {
            revision: changed.revision,
        })
        .unwrap();
    assert!(cancelled.changes.is_empty());
    assert_eq!(
        cancelled.settings.language().value,
        LanguageSetting::Fixed(kubesmith_core::schema::Language::En)
    );
}

#[test]
fn settings_apply_reload_keeps_changes_and_reports_conflict_without_losing_draft() {
    let folder = Folder::new();
    let path = folder.write("user.toml", "[appearance]\nmode = 'light'\n");
    let settings =
        kubesmith_core::settings::load(&folder.env(), Overrides::default().with_config(&path))
            .unwrap();
    let mut workspace = Workspace::browser_empty(settings, 10);
    let detail = workspace
        .settings_editor(SettingsEditorRequest::Detail)
        .unwrap();
    let changed = workspace
        .settings_editor(SettingsEditorRequest::Set {
            revision: detail.revision,
            key: Key::ThemeMode,
            value: Value::Theme(ThemeMode::Dark),
        })
        .unwrap();
    std::fs::write(&path, "[appearance]\nmode = 'system'\n").unwrap();
    let reloaded = workspace
        .settings_editor(SettingsEditorRequest::Reload {
            revision: changed.revision,
        })
        .unwrap();
    assert_eq!(reloaded.settings.theme().value, ThemeMode::System);
    assert_eq!(reloaded.changes.len(), 1);
    assert_eq!(
        reloaded.changes[0].after,
        Some(Value::Theme(ThemeMode::Dark))
    );
    std::fs::write(&path, "[appearance]\nmode = 'light'\n").unwrap();

    let conflict = workspace.settings_editor(SettingsEditorRequest::Apply {
        revision: reloaded.revision,
    });
    assert!(matches!(conflict, Err(SettingsEditorError::Save(error)) if error.is_conflict()));
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "[appearance]\nmode = 'light'\n"
    );
}

#[test]
fn settings_commands_use_the_host_submission_and_opaque_revision() {
    let folder = Folder::new();
    let settings = loaded(&folder, "[general]\nlanguage = 'en'\n");
    let owner = WorkspaceOwner::spawn(OwnerStart::Browser { settings }, 10, || NOW).unwrap();
    let context = SettingsContext::new(owner.submission());
    let detail = context.detail().unwrap().wait().unwrap();
    let changed = settings_set(
        &context,
        SettingsSetArgs {
            revision: detail.revision.clone(),
            key: SettingsKeyDto::Language,
            value: SettingsValueDto::Language {
                value: LanguageDto::Ru,
            },
        },
    )
    .unwrap()
    .wait()
    .unwrap();
    assert_eq!(changed.settings.language.value, LanguageDto::En);
    assert_eq!(
        changed.changes[0].after,
        Some(SettingsValueDto::Language {
            value: LanguageDto::Ru
        })
    );
    assert_ne!(changed.revision, detail.revision);
    owner.join().unwrap();
}

#[test]
fn settings_count_dto_rejects_values_that_javascript_cannot_represent_exactly() {
    let value = usize::try_from(9_007_199_254_740_992_u64).unwrap();
    let error: Result<Value, _> = SettingsValueDto::Count { value }.try_into();
    assert!(error.is_err());
}
