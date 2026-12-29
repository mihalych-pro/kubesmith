//! Unit tests of the settings draft, the preview and the save.

use std::path::{Path, PathBuf};

use super::test_support::{unix_env, write_file};
use super::*;
use crate::schema::Language;

/// Return the user file `~/.config/kubesmith/config.<extension>` of `root`.
fn user_file(root: &Path, extension: &str) -> PathBuf {
    root.join(format!("home/.config/kubesmith/config.{extension}"))
}

/// Write `text` to the user file of `root` and start a draft on its load.
fn draft_on(root: &Path, extension: &str, text: &str) -> Draft {
    write_file(&user_file(root, extension), text);
    draft_with(root, Overrides::default())
}

/// Start a draft on the load of the Unix environment of `root`.
fn draft_with(root: &Path, overrides: Overrides) -> Draft {
    Draft::new(load(&unix_env(root), overrides).unwrap())
}

/// Return the value of a fixed language.
fn language(language: Language) -> Value {
    Value::Language(LanguageSetting::Fixed(language))
}

/// Return a list value of `items`.
fn list(items: &[&str]) -> Value {
    Value::List(items.iter().map(|item| (*item).to_owned()).collect())
}

/// Save `draft` and return the new text of the user file of `root`.
fn save_and_read(draft: &Draft, root: &Path, extension: &str) -> String {
    let preview = draft.preview().unwrap();
    draft.save().unwrap();
    let text = std::fs::read_to_string(user_file(root, extension)).unwrap();
    assert_eq!(text, preview, "the save writes the preview");
    text
}

/// Return the raw lines of `text`: split after each `\n`, without the `\n`.
/// A `\r` before the `\n` stays, so a changed line break counts as a change.
fn raw_lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n')
        .map(|line| line.strip_suffix('\n').unwrap_or(line))
        .collect()
}

/// Return the raw lines of `after` that differ from the raw lines of
/// `before` at the same position. Both texts have the same number of lines
/// and the same end.
fn changed_lines<'a>(before: &str, after: &'a str) -> Vec<&'a str> {
    let (old, new) = (raw_lines(before), raw_lines(after));
    assert_eq!(old.len(), new.len(), "{after:?}");
    assert_eq!(before.ends_with('\n'), after.ends_with('\n'));
    old.into_iter()
        .zip(new)
        .filter(|(old, new)| old != new)
        .map(|(_, new)| new)
        .collect()
}

#[test]
fn draft_refuses_an_invalid_value_and_stays_unchanged() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_with(root.path(), Overrides::default());

    assert_eq!(
        draft.set(Key::Ignore, list(&["[z-a]"])),
        Err(ValueProblem::InvalidPattern { index: Some(0) })
    );
    assert_eq!(
        draft.set(Key::MaxDepth, Value::Count(0)),
        Err(ValueProblem::NotAllowed)
    );
    assert_eq!(
        draft.set(Key::ReadOnly, Value::Count(1)),
        Err(ValueProblem::WrongType)
    );
    assert!(draft.is_empty());
    assert_eq!(draft.changes(), []);
}

#[test]
fn change_back_to_the_stored_value_leaves_no_change() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_with(root.path(), Overrides::default());

    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::Dark))
        .unwrap();
    assert_eq!(
        draft.changes(),
        [Change {
            key: Key::ThemeMode,
            before: Some(Value::Theme(ThemeMode::System)),
            after: Some(Value::Theme(ThemeMode::Dark)),
            overridden: false,
        }]
    );
    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::System))
        .unwrap();

    assert!(draft.is_empty());
    assert_eq!(draft.changes(), []);
}

#[test]
fn revert_drops_one_change() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_with(root.path(), Overrides::default());
    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::Dark))
        .unwrap();
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();

    draft.revert(Key::ThemeMode);

    let keys: Vec<Key> = draft.changes().iter().map(|change| change.key).collect();
    assert_eq!(keys, [Key::ReadOnly]);
}

#[test]
fn reset_lists_the_next_layer_value_and_removes_the_key() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &root.path().join("xdg-dirs/kubesmith/config.toml"),
        "[files]\nmax_depth = 3\n",
    );
    let text = "[files]\nmax_depth = 2\nread_only = true\n";
    let mut draft = draft_on(root.path(), "toml", text);

    draft.reset(Key::MaxDepth);
    draft.reset(Key::Ignore);

    assert_eq!(
        draft.changes(),
        [Change {
            key: Key::MaxDepth,
            before: Some(Value::Count(2)),
            after: Some(Value::Count(3)),
            overridden: false,
        }]
    );
    assert_eq!(
        save_and_read(&draft, root.path(), "toml"),
        "[files]\nread_only = true\n"
    );
}

#[test]
fn toml_save_keeps_the_comment_after_a_value() {
    let root = tempfile::tempdir().unwrap();
    let text = "# kubesmith settings\n[general]\nlanguage = \"en\"   # my choice\n\n\
                [tui]\nmouse = true # later key\n";
    let mut draft = draft_on(root.path(), "toml", text);

    draft.set(Key::Language, language(Language::Ru)).unwrap();

    assert_eq!(
        draft.loaded().user_text(),
        Some(text),
        "old side of the diff"
    );
    let saved = save_and_read(&draft, root.path(), "toml");
    assert_eq!(
        changed_lines(text, &saved),
        ["language = \"ru\"   # my choice"]
    );
}

#[test]
fn toml_save_edits_inline_tables_and_dotted_keys_in_place() {
    let root = tempfile::tempdir().unwrap();
    let text = "general.language = \"en\" # dotted\n\
                appearance = { mode = \"light\", dark_scheme = \"night\" }\n\
                fonts = { family = \"Inter\", size = 13 }\n";
    let mut draft = draft_on(root.path(), "toml", text);

    draft.set(Key::Language, language(Language::De)).unwrap();
    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::Dark))
        .unwrap();

    let saved = save_and_read(&draft, root.path(), "toml");
    assert_eq!(
        saved,
        "general.language = \"de\" # dotted\n\
         appearance = { mode = \"dark\", dark_scheme = \"night\" }\n\
         fonts = { family = \"Inter\", size = 13 }\n"
    );
}

#[test]
fn toml_save_adds_a_key_to_its_table_and_a_missing_section_at_the_end() {
    let root = tempfile::tempdir().unwrap();
    let text = "[general]\nlanguage = \"en\"\n\n# scan rules\n[files]\nmax_depth = 2 # deep\n\n\
                [tui]\nmouse = true\n";
    let mut draft = draft_on(root.path(), "toml", text);

    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();
    draft
        .set(Key::SourceFolders, list(&["~/.kube", "/srv/kube"]))
        .unwrap();

    let saved = save_and_read(&draft, root.path(), "toml");
    assert_eq!(
        saved,
        "[general]\nlanguage = \"en\"\n\n# scan rules\n[files]\nmax_depth = 2 # deep\nread_only = true\n\n\
         [tui]\nmouse = true\n\n\
         [sources]\nfolders = [\"~/.kube\", \"/srv/kube\"]\n"
    );
}

#[test]
fn toml_save_replaces_a_list_and_keeps_its_comment() {
    let root = tempfile::tempdir().unwrap();
    let text = "[files]\nignore = [\"*.tmp\"] # skip these\nmax_depth = 2\n";
    let mut draft = draft_on(root.path(), "toml", text);

    draft.set(Key::Ignore, list(&["*.tmp", "old-*"])).unwrap();

    let saved = save_and_read(&draft, root.path(), "toml");
    assert_eq!(
        changed_lines(text, &saved),
        ["ignore = [\"*.tmp\", \"old-*\"] # skip these"]
    );
}

#[test]
fn toml_comment_only_file_keeps_the_comment_on_top() {
    let root = tempfile::tempdir().unwrap();
    let text = "# kubesmith settings\n# edit with care\n";
    let mut draft = draft_on(root.path(), "toml", text);

    draft.set(Key::Language, language(Language::Ru)).unwrap();

    let saved = save_and_read(&draft, root.path(), "toml");
    assert_eq!(
        saved,
        "# kubesmith settings\n# edit with care\n[general]\nlanguage = \"ru\"\n"
    );
}

#[test]
fn yaml_save_keeps_a_flow_mapping_and_the_other_lines() {
    let root = tempfile::tempdir().unwrap();
    let text = "# my settings\ngeneral: {language: en}\ntui:\n  mouse: true # later key\n";
    let mut draft = draft_on(root.path(), "yaml", text);

    draft.set(Key::Language, language(Language::De)).unwrap();

    let saved = save_and_read(&draft, root.path(), "yaml");
    assert_eq!(changed_lines(text, &saved), ["general: {language: de}"]);
}

#[test]
fn yaml_save_adds_a_key_and_a_missing_section() {
    let root = tempfile::tempdir().unwrap();
    let text = "general:\n  language: en # mine\nappearance: {mode: dark}\n";
    let mut draft = draft_on(root.path(), "yaml", text);

    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::Light))
        .unwrap();
    draft.set(Key::MaxDepth, Value::Count(2)).unwrap();
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();

    let saved = save_and_read(&draft, root.path(), "yaml");
    assert_eq!(
        saved,
        "general:\n  language: en # mine\nappearance: {mode: light}\n\
         files:\n  max_depth: 2\n  read_only: true\n"
    );
}

#[test]
fn yaml_save_replaces_list_items_and_keeps_the_key_line() {
    let root = tempfile::tempdir().unwrap();
    let text = "files:\n  ignore: # skip these\n    - '*.tmp'\n    - '*.swp'\n  max_depth: 2\n";
    let mut draft = draft_on(root.path(), "yaml", text);

    draft.set(Key::Ignore, list(&["old-*"])).unwrap();
    let saved = save_and_read(&draft, root.path(), "yaml");
    assert_eq!(
        saved,
        "files:\n  ignore: # skip these\n    - 'old-*'\n  max_depth: 2\n"
    );

    let mut draft = draft_with(root.path(), Overrides::default());
    draft
        .set(Key::Ignore, list(&["old-*", "no", "*.bak"]))
        .unwrap();
    let saved = save_and_read(&draft, root.path(), "yaml");
    assert_eq!(
        saved,
        "files:\n  ignore: # skip these\n    - 'old-*'\n    - 'no'\n    - '*.bak'\n  max_depth: 2\n"
    );
}

#[test]
fn yaml_save_fills_a_null_section_and_a_flow_list_in_place() {
    let root = tempfile::tempdir().unwrap();
    let text = "general:\nfiles:\n  ignore: [x] # skip\n";
    let mut draft = draft_on(root.path(), "yaml", text);

    draft.set(Key::Language, language(Language::Ru)).unwrap();
    draft.set(Key::Ignore, list(&["a", "b"])).unwrap();

    assert_eq!(
        save_and_read(&draft, root.path(), "yaml"),
        "general:\n  language: ru\nfiles:\n  ignore: [a, b] # skip\n"
    );
}

#[test]
fn yaml_save_of_an_empty_list_reads_back_as_an_empty_list() {
    let root = tempfile::tempdir().unwrap();
    let text = "files:\n  ignore:\n    - '*.tmp'\n";
    let mut draft = draft_on(root.path(), "yaml", text);

    draft.set(Key::Ignore, list(&[])).unwrap();
    let saved = draft.save().unwrap();

    assert_eq!(saved.stored(Key::Ignore).value, Some(list(&[])));
    assert_eq!(saved.stored(Key::Ignore).origin, Origin::UserFile);
}

#[test]
fn first_save_into_an_empty_yaml_file_writes_a_block_mapping() {
    for (text, kept) in [
        ("", ""),
        ("# settings\n", "# settings\n"),
        ("---\n", "---\n"),
        ("null\n", ""),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), "yaml", text);

        draft.set(Key::Language, language(Language::Ru)).unwrap();
        draft.set(Key::MaxDepth, Value::Count(2)).unwrap();

        let saved = save_and_read(&draft, root.path(), "yaml");
        assert_eq!(
            saved,
            format!("{kept}general:\n  language: ru\nfiles:\n  max_depth: 2\n"),
            "{text:?}"
        );
    }
}

#[test]
fn first_save_without_a_file_creates_config_toml_in_a_private_folder() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_with(root.path(), Overrides::default());
    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::Dark))
        .unwrap();

    let saved = draft.save().unwrap();

    let path = user_file(root.path(), "toml");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[appearance]\nmode = \"dark\"\n"
    );
    assert_eq!(saved.theme().origin, Origin::UserFile);
    assert_eq!(saved.search().user.as_ref().unwrap().path, path);
    assert!(!root.path().join("bin").exists(), "no portable file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
        let file_mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(file_mode & 0o777, 0o600);
    }
}

#[test]
fn first_save_to_a_missing_explicit_path_uses_its_format() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("custom/settings.yml");
    let mut draft = draft_with(root.path(), Overrides::default().with_config(&path));
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();

    draft.save().unwrap();

    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "files:\n  read_only: true\n"
    );
}

#[test]
fn save_without_changes_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let draft = draft_with(root.path(), Overrides::default());

    draft.save().unwrap();

    assert_eq!(draft.preview().unwrap(), "");
    assert!(!user_file(root.path(), "toml").exists());
}

#[test]
fn save_of_one_key_changes_only_that_value() {
    let root = tempfile::tempdir().unwrap();
    let text = "[general]\nlanguage = \"en\"\n[files]\nmax_depth = 2\nread_only = false\n";
    let mut draft = draft_on(root.path(), "toml", text);

    draft.set(Key::MaxDepth, Value::Count(4)).unwrap();

    let saved = save_and_read(&draft, root.path(), "toml");
    assert_eq!(changed_lines(text, &saved), ["max_depth = 4"]);
    assert!(!saved.contains("arg_patterns"));
}

#[test]
fn absent_secret_patterns_are_not_written() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_with(root.path(), Overrides::default());
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();
    draft.set(Key::SecretArgPatterns, list(&["token"])).unwrap();
    draft.revert(Key::SecretArgPatterns);

    draft.save().unwrap();

    let text = std::fs::read_to_string(user_file(root.path(), "toml")).unwrap();
    assert_eq!(text, "[files]\nread_only = true\n");
}

#[test]
fn saving_unrelated_settings_does_not_write_the_builtin_env_policy() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_with(root.path(), Overrides::default());
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();

    let saved = draft.save().unwrap();

    assert_eq!(saved.user_text(), Some("[files]\nread_only = true\n"));
    assert!(saved.secret_env_patterns().value.is_secret("AWS_REGION"));
}

#[test]
fn saving_and_resetting_a_user_env_list_keeps_other_settings() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &root.path().join("xdg-dirs/kubesmith/config.toml"),
        "[secrets]\nenv_patterns = [\"sys_*\"]\n",
    );
    let mut draft = draft_on(
        root.path(),
        "yaml",
        "# schema choices\nsecrets:\n  arg_patterns: ['custom']\n  env_patterns: []\n",
    );

    assert_eq!(
        draft.set(Key::SecretEnvPatterns, list(&[])),
        Err(ValueProblem::NotAllowed)
    );
    assert!(draft.is_empty());
    assert!(
        draft
            .loaded()
            .secret_env_patterns()
            .value
            .is_secret("AWS_REGION")
    );

    draft
        .set(Key::SecretEnvPatterns, list(&["local_*"]))
        .unwrap();
    let saved = draft.save().unwrap();
    assert!(saved.problems().is_empty());
    assert!(saved.user_text().unwrap().contains("# schema choices\n"));
    assert!(
        saved
            .user_text()
            .unwrap()
            .contains("arg_patterns: ['custom']")
    );
    let effective = saved.secret_env_patterns();
    assert_eq!(effective.origin, Origin::UserFile);
    assert!(effective.value.is_secret("LOCAL_TOKEN"));
    assert!(!effective.value.is_secret("SYS_TOKEN"));

    let mut draft = Draft::new(saved);
    draft.reset(Key::SecretEnvPatterns);
    let restored = draft.save().unwrap();
    assert!(!restored.user_text().unwrap().contains("env_patterns"));
    assert!(
        restored
            .user_text()
            .unwrap()
            .contains("arg_patterns: ['custom']")
    );
    assert!(restored.secret_env_patterns().value.is_secret("SYS_TOKEN"));
    assert!(
        !restored
            .secret_env_patterns()
            .value
            .is_secret("LOCAL_TOKEN")
    );
}

#[test]
fn override_is_never_saved() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[general]\nlanguage = \"en\"\n[files]\nignore = [\"*.tmp\"]\n",
    );
    let overrides = Overrides::default()
        .with_language(Language::Ru)
        .with_extra_ignore(vec!["old-*".to_owned()])
        .unwrap();
    let mut draft = draft_with(root.path(), overrides);
    assert_eq!(
        draft.loaded().language().value,
        LanguageSetting::Fixed(Language::Ru)
    );

    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::Dark))
        .unwrap();
    let saved = draft.save().unwrap();

    assert_eq!(
        std::fs::read_to_string(user_file(root.path(), "toml")).unwrap(),
        "[general]\nlanguage = \"en\"\n[files]\nignore = [\"*.tmp\"]\n\n\
         [appearance]\nmode = \"dark\"\n"
    );
    assert!(saved.language().is_overridden());
    assert_eq!(saved.list(Key::Ignore).value, ["*.tmp", "old-*"]);
}

#[test]
fn change_of_an_overridden_key_is_marked() {
    let root = tempfile::tempdir().unwrap();
    let overrides = Overrides::default().with_language(Language::Ru);
    let mut draft = draft_with(root.path(), overrides);

    draft.set(Key::Language, language(Language::De)).unwrap();

    assert_eq!(
        draft.changes(),
        [Change {
            key: Key::Language,
            before: Some(Value::Language(LanguageSetting::System)),
            after: Some(language(Language::De)),
            overridden: true,
        }]
    );
}

#[test]
fn save_after_an_outside_change_is_a_conflict_and_rebase_keeps_the_changes() {
    let root = tempfile::tempdir().unwrap();
    let path = user_file(root.path(), "toml");
    let mut draft = draft_on(root.path(), "toml", "[appearance]\nmode = \"light\"\n");
    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::Dark))
        .unwrap();
    let other = "[appearance]\nmode = \"light\"\n[general]\nlanguage = \"de\"\n";
    std::fs::write(&path, other).unwrap();

    let error = draft.save().unwrap_err();
    assert!(error.is_conflict(), "{error}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), other);

    draft.rebase(draft.loaded().reload().unwrap());
    let keys: Vec<Key> = draft.changes().iter().map(|change| change.key).collect();
    assert_eq!(keys, [Key::ThemeMode]);
    draft.save().unwrap();

    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[appearance]\nmode = \"dark\"\n[general]\nlanguage = \"de\"\n"
    );
}

#[test]
fn rebase_drops_a_change_equal_to_the_newer_value() {
    let root = tempfile::tempdir().unwrap();
    let path = user_file(root.path(), "toml");
    let mut draft = draft_on(root.path(), "toml", "[appearance]\nmode = \"light\"\n");
    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::Dark))
        .unwrap();
    std::fs::write(&path, "[appearance]\nmode = \"dark\"\n").unwrap();

    draft.rebase(draft.loaded().reload().unwrap());

    assert!(draft.is_empty());
}

#[test]
fn save_returns_a_load_for_the_next_save() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_on(root.path(), "yaml", "general: {language: en}\n");
    draft.set(Key::Language, language(Language::Es)).unwrap();

    let saved = draft.save().unwrap();
    let mut next = Draft::new(saved);
    next.set(Key::ReadOnly, Value::Bool(true)).unwrap();
    next.save().unwrap();

    assert_eq!(
        std::fs::read_to_string(user_file(root.path(), "yaml")).unwrap(),
        "general: {language: es}\nfiles:\n  read_only: true\n"
    );
}

#[test]
fn save_over_a_broken_file_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let path = user_file(root.path(), "toml");
    let mut draft = draft_on(root.path(), "toml", "[general");
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();

    let error = draft.save().unwrap_err();

    assert!(matches!(error, SaveError::NotSaveable), "{error}");
    assert!(draft.preview().is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[general");
}

#[test]
fn save_without_a_place_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let env = SearchEnv {
        home: None,
        ..unix_env(root.path())
    };
    let mut draft = Draft::new(load(&env, Overrides::default()).unwrap());
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();

    assert!(matches!(draft.save(), Err(SaveError::NoLocation)));
}

#[test]
fn save_fixes_an_invalid_value_even_when_it_equals_the_next_layer() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_on(root.path(), "toml", "[appearance]\nmode = \"blue\"\n");

    draft
        .set(Key::ThemeMode, Value::Theme(ThemeMode::System))
        .unwrap();

    assert_eq!(draft.changes().len(), 1);
    assert_eq!(
        save_and_read(&draft, root.path(), "toml"),
        "[appearance]\nmode = \"system\"\n"
    );
}

#[test]
fn add_recent_puts_the_path_first_without_duplicates() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_on(
        root.path(),
        "toml",
        "[sources]\nrecent = [\"/a\", \"/b\", \"/c\"]\n",
    );

    draft.add_recent("/b").unwrap();
    assert_eq!(draft.changes()[0].after, Some(list(&["/b", "/a", "/c"])));
    for index in 0..12 {
        draft.add_recent(format!("/new-{index}")).unwrap();
    }

    let Some(Value::List(recent)) = &draft.changes()[0].after else {
        panic!("recent is a list");
    };
    assert_eq!(recent.len(), RECENT_LIMIT);
    assert_eq!(recent[0], "/new-11");
    assert_eq!(
        draft.add_recent(""),
        Err(ValueProblem::EmptyItem { index: 0 })
    );
}

#[test]
fn section_that_is_not_a_table_stops_the_save_of_its_keys() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_on(root.path(), "toml", "files = 3\n");
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();

    assert!(matches!(
        draft.save(),
        Err(SaveError::SectionNotTable { section: "files" })
    ));
}

#[test]
fn save_keeps_crlf_line_breaks_in_both_formats() {
    for (extension, text, changed) in [
        (
            "toml",
            "# settings\r\n[general]\r\nlanguage = \"en\" # mine\r\n\r\n[files]\r\nmax_depth = 2\r\n",
            "language = \"ru\" # mine\r",
        ),
        (
            "yaml",
            "# settings\r\ngeneral:\r\n  language: en # mine\r\nfiles:\r\n  max_depth: 2\r\n",
            "  language: ru # mine\r",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), extension, text);

        draft.set(Key::Language, language(Language::Ru)).unwrap();

        let saved = save_and_read(&draft, root.path(), extension);
        assert_eq!(changed_lines(text, &saved), [changed], "{extension}");
    }
}

#[test]
fn new_lines_of_a_crlf_file_use_crlf() {
    for (extension, text) in [
        ("toml", "[general]\r\nlanguage = \"en\"\r\n"),
        ("yaml", "general:\r\n  language: en\r\n"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), extension, text);

        draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();
        draft.set(Key::Ignore, list(&["*.tmp"])).unwrap();

        let saved = save_and_read(&draft, root.path(), extension);
        assert!(saved.starts_with(text), "{saved:?}");
        assert_eq!(
            saved.matches('\n').count(),
            saved.matches("\r\n").count(),
            "{saved:?}"
        );
    }
}

#[test]
fn save_keeps_a_byte_order_mark_in_both_formats() {
    for (extension, text, changed) in [
        (
            "toml",
            "\u{feff}[general]\nlanguage = \"en\"\n",
            "language = \"de\"",
        ),
        (
            "yaml",
            "\u{feff}general:\n  language: en\n",
            "  language: de",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), extension, text);
        assert_eq!(
            draft.loaded().language().value,
            LanguageSetting::Fixed(Language::En)
        );

        draft.set(Key::Language, language(Language::De)).unwrap();

        let saved = save_and_read(&draft, root.path(), extension);
        assert_eq!(changed_lines(text, &saved), [changed], "{extension}");
        assert!(saved.starts_with('\u{feff}'));
        assert!(!saved[3..].contains('\u{feff}'));
    }
}

#[test]
fn file_with_mixed_line_breaks_gets_its_first_line_break_everywhere() {
    for (text, expected) in [
        (
            "a = 1\r\n[general]\nlanguage = \"en\"\n",
            "a = 1\r\n[general]\r\nlanguage = \"ru\"\r\n",
        ),
        (
            "a = 1\n[general]\r\nlanguage = \"en\"\r\n",
            "a = 1\n[general]\nlanguage = \"ru\"\n",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), "toml", text);

        draft.set(Key::Language, language(Language::Ru)).unwrap();

        assert_eq!(save_and_read(&draft, root.path(), "toml"), expected);
    }
}

#[test]
fn yaml_file_with_mixed_line_breaks_keeps_its_unchanged_lines() {
    for (text, expected) in [
        (
            "# a\n# b\r\nfiles:\r\n  max_depth: 2\n",
            "# a\n# b\r\nfiles:\r\n  max_depth: 3\n  read_only: true\n",
        ),
        (
            "# a\r\n# b\nfiles:\n  max_depth: 2\r\n",
            "# a\r\n# b\nfiles:\n  max_depth: 3\r\n  read_only: true\r\n",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), "yaml", text);

        draft.set(Key::MaxDepth, Value::Count(3)).unwrap();
        draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();

        assert_eq!(
            save_and_read(&draft, root.path(), "yaml"),
            expected,
            "{text:?}"
        );
    }
}

#[test]
fn toml_new_section_goes_after_the_comments_below_the_last_table() {
    let root = tempfile::tempdir().unwrap();
    let text = "[files]\nmax_depth = 2\n# read_only = true\n";
    let mut draft = draft_on(root.path(), "toml", text);

    draft.set(Key::Language, language(Language::Ru)).unwrap();

    assert_eq!(
        save_and_read(&draft, root.path(), "toml"),
        "[files]\nmax_depth = 2\n# read_only = true\n[general]\nlanguage = \"ru\"\n"
    );
}

#[test]
fn first_save_into_a_yaml_file_with_an_end_marker() {
    for (text, before, after) in [
        ("---\n...\n", "---\n", "...\n"),
        ("--- # settings\n...\n", "--- # settings\n", "...\n"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), "yaml", text);

        draft.set(Key::Language, language(Language::Ru)).unwrap();

        assert_eq!(
            save_and_read(&draft, root.path(), "yaml"),
            format!("{before}general:\n  language: ru\n{after}"),
            "{text:?}"
        );
    }
}

#[test]
fn yaml_alias_or_tag_at_the_key_is_replaced_in_place() {
    for (text, key, value, changed) in [
        (
            "defaults: {mode: &d dark}\nappearance:\n  mode: *d # keep me\n  extra: 1\n",
            Key::ThemeMode,
            Value::Theme(ThemeMode::Light),
            "  mode: light # keep me",
        ),
        (
            "files:\n  max_depth: !!int 3 # keep me\n  read_only: true\n",
            Key::MaxDepth,
            Value::Count(4),
            "  max_depth: 4 # keep me",
        ),
        (
            "b: &b en\ngeneral: {language: *b, extra: 1} # keep me\n",
            Key::Language,
            language(Language::Ru),
            "general: {language: ru, extra: 1} # keep me",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), "yaml", text);

        draft.set(key, value.clone()).unwrap();
        let saved = draft.save().unwrap();

        let written = std::fs::read_to_string(user_file(root.path(), "yaml")).unwrap();
        assert_eq!(changed_lines(text, &written), [changed], "{text:?}");
        assert_eq!(saved.stored(key).value, Some(value), "{text:?}");
    }
}

#[test]
fn yaml_tagged_block_value_is_replaced_and_the_next_keys_stay() {
    for (text, key, value, expected) in [
        (
            "files:\n  ignore: !!seq\n    - a\n  my_note: keep # n\ntui: 1\n",
            Key::Ignore,
            list(&["c"]),
            "files:\n  ignore:\n    - c\n  my_note: keep # n\ntui: 1\n",
        ),
        (
            "files:\n  ignore: !!seq\n    - a\n    - b\n  max_depth: 2 # m\n",
            Key::Ignore,
            list(&["c"]),
            "files:\n  ignore:\n    - c\n  max_depth: 2 # m\n",
        ),
        (
            "general:\n  language: !!map\n    x: 1\n  other: 2\n",
            Key::Language,
            language(Language::Ru),
            "general:\n  language: ru\n  other: 2\n",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), "yaml", text);

        draft.set(key, value).unwrap();

        assert_eq!(
            save_and_read(&draft, root.path(), "yaml"),
            expected,
            "{text:?}"
        );
    }
}

#[test]
fn yaml_alias_of_a_list_at_the_key_is_replaced_in_place() {
    let root = tempfile::tempdir().unwrap();
    let text = "x: &i ['*.tmp']\nfiles:\n  ignore: *i # keep me\n  read_only: true\n";
    let mut draft = draft_on(root.path(), "yaml", text);

    draft.set(Key::Ignore, list(&["old-*"])).unwrap();

    assert_eq!(
        save_and_read(&draft, root.path(), "yaml"),
        "x: &i ['*.tmp']\nfiles:\n  ignore: # keep me\n    - 'old-*'\n  read_only: true\n"
    );
}

#[test]
fn yaml_alias_items_of_a_list_are_replaced() {
    let root = tempfile::tempdir().unwrap();
    let text = "defaults: {skip: &s '*.tmp'}\nfiles:\n  ignore: [*s, '*.swp']\n";
    let mut draft = draft_on(root.path(), "yaml", text);

    draft.set(Key::Ignore, list(&["*.swp", "old-*"])).unwrap();
    let saved = draft.save().unwrap();

    assert_eq!(
        saved.stored(Key::Ignore).value,
        Some(list(&["*.swp", "old-*"]))
    );
    assert!(
        std::fs::read_to_string(user_file(root.path(), "yaml"))
            .unwrap()
            .starts_with("defaults: {skip: &s '*.tmp'}\n")
    );
}

#[test]
fn web_password_cannot_enter_a_settings_draft() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_on(
        root.path(),
        "toml",
        "[web]\npassword = \"fictional-password\"\n",
    );

    let error = draft
        .set(
            Key::WebPassword,
            Value::Secret(crate::settings::SecretString::new("other-password")),
        )
        .unwrap_err();

    assert_eq!(error, ValueProblem::NotAllowed);
    assert!(draft.is_empty());
}

#[test]
fn yaml_section_with_a_referenced_anchor_is_refused() {
    let text = "files: &f\n  max_depth: 2\ntui:\n  scan: *f\n";
    let edits: [fn(&mut Draft); 3] = [
        |draft| draft.set(Key::MaxDepth, Value::Count(3)).unwrap(),
        |draft| draft.set(Key::ReadOnly, Value::Bool(true)).unwrap(),
        |draft| draft.reset(Key::MaxDepth),
    ];
    for edit in edits {
        let root = tempfile::tempdir().unwrap();
        let mut draft = draft_on(root.path(), "yaml", text);
        edit(&mut draft);

        let error = draft.save().unwrap_err();

        assert!(matches!(error, SaveError::YamlReference { .. }), "{error}");
        assert_eq!(
            std::fs::read_to_string(user_file(root.path(), "yaml")).unwrap(),
            text
        );
    }
}

#[test]
fn yaml_section_with_an_unused_anchor_can_be_edited() {
    let root = tempfile::tempdir().unwrap();
    let mut draft = draft_on(root.path(), "yaml", "files: &f\n  max_depth: 2\n");

    draft.set(Key::MaxDepth, Value::Count(3)).unwrap();

    assert_eq!(
        save_and_read(&draft, root.path(), "yaml"),
        "files: &f\n  max_depth: 3\n"
    );
}

#[test]
fn yaml_anchor_at_the_key_or_an_alias_section_is_refused() {
    for (text, reset) in [
        ("appearance:\n  mode: &m dark\nother: *m\n", false),
        ("appearance:\n  mode: &m dark\nother: *m\n", true),
        ("base: &b {mode: light}\nappearance: *b\n", false),
        ("appearance: !!map {mode: light}\n", false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = user_file(root.path(), "yaml");
        let mut draft = draft_on(root.path(), "yaml", text);
        if reset {
            draft.reset(Key::ThemeMode);
        } else {
            draft
                .set(Key::ThemeMode, Value::Theme(ThemeMode::System))
                .unwrap();
        }

        let error = draft.save().unwrap_err();

        assert!(
            matches!(
                error,
                SaveError::YamlReference {
                    key: Key::ThemeMode
                }
            ),
            "{text:?}: {error}"
        );
        assert!(error.to_string().contains("appearance.mode"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
}
