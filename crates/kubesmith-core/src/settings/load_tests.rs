//! Unit tests of the settings load: layers, overrides, origins and problems.

use std::path::{Path, PathBuf};

use super::test_support::{unix_env, windows_env, write_file};
use super::*;
use crate::discovery::DEFAULT_BACKUP_PATTERNS;
use crate::schema::Language;

/// Return the user file `~/.config/kubesmith/config.<extension>` of `root`.
fn user_file(root: &Path, extension: &str) -> PathBuf {
    root.join(format!("home/.config/kubesmith/config.{extension}"))
}

/// Return the system file of the first XDG folder of `root`.
fn system_file(root: &Path) -> PathBuf {
    root.join("xdg-dirs/kubesmith/config.toml")
}

/// Load the settings of the Unix environment of `root` without overrides.
fn load_unix(root: &Path) -> Loaded {
    load(&unix_env(root), Overrides::default()).unwrap()
}

/// Return the places and kinds of the problems of `loaded`.
fn problem_places(loaded: &Loaded) -> Vec<(PathBuf, ProblemPlace, ProblemKind)> {
    loaded
        .problems()
        .iter()
        .map(|problem| (problem.file.clone(), problem.place, problem.kind))
        .collect()
}

#[test]
fn no_settings_file_gives_every_default_with_the_built_in_origin() {
    let root = tempfile::tempdir().unwrap();

    let loaded = load_unix(root.path());

    for key in Key::ALL {
        let effective = loaded.value(key);
        assert_eq!(effective.value, key.default_value(), "{key}");
        assert_eq!(effective.origin, Origin::BuiltIn, "{key}");
    }
    assert_eq!(loaded.language().value, LanguageSetting::System);
    assert_eq!(loaded.theme().value, ThemeMode::System);
    assert_eq!(loaded.max_depth().value, 1);
    assert!(!loaded.flag(Key::ReadOnly).value);
    assert!(loaded.flag(Key::BackupBeforeFirstWrite).value);
    assert_eq!(
        loaded.list(Key::BackupPatterns).value,
        DEFAULT_BACKUP_PATTERNS
    );
    assert!(loaded.paths(Key::SourceFiles).value.is_empty());
    assert!(loaded.problems().is_empty());
    assert!(loaded.can_save());
}

#[test]
fn absent_secret_patterns_mean_the_built_in_list() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[general]\nlanguage = \"en\"\n",
    );

    let effective = load_unix(root.path()).secret_arg_patterns();

    assert_eq!(effective.value, SecretArgPatterns::BuiltIn);
    assert_eq!(effective.origin, Origin::BuiltIn);
}

#[test]
fn web_password_is_loaded_as_a_redacted_secret() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[web]\npassword = \"fictional-password\"\n",
    );

    let loaded = load_unix(root.path());
    let password = loaded.web_password();

    assert_eq!(
        password.value.as_ref().unwrap().expose(),
        "fictional-password"
    );
    assert_eq!(password.origin, Origin::UserFile);
    assert!(!format!("{loaded:?}").contains("fictional-password"));
    assert!(!format!("{password:?}").contains("fictional-password"));
}

#[test]
fn empty_web_password_is_absent() {
    let root = tempfile::tempdir().unwrap();
    write_file(&user_file(root.path(), "toml"), "[web]\npassword = \"\"\n");

    let loaded = load_unix(root.path());

    assert_eq!(loaded.web_password().value, None);
}

#[test]
fn user_secret_patterns_are_the_user_list() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[secrets]\narg_patterns = [\"client-secret\"]\n",
    );

    let effective = load_unix(root.path()).secret_arg_patterns();

    assert_eq!(
        effective.value,
        SecretArgPatterns::User(vec!["client-secret".to_owned()])
    );
    assert_eq!(effective.origin, Origin::UserFile);
}

#[test]
fn absent_secret_env_patterns_match_every_name() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[secrets]\narg_patterns = [\"auth\"]\n",
    );

    let effective = load_unix(root.path()).secret_env_patterns();

    assert_eq!(effective.origin, Origin::BuiltIn);
    assert!(effective.value.is_secret("AWS_REGION"));
    assert!(effective.value.is_secret("D8_TOKEN"));
}

#[test]
fn secret_env_patterns_match_full_names_in_both_formats() {
    for (extension, text) in [
        (
            "toml",
            r#"[secrets]
arg_patterns = ["credential"]
env_patterns = ["exact", "*_token"]
"#,
        ),
        (
            "yaml",
            "secrets:\n  arg_patterns: ['credential']\n  env_patterns: ['exact', '*_token']\n",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        write_file(&user_file(root.path(), extension), text);
        let loaded = load_unix(root.path());
        let effective = loaded.secret_env_patterns();

        assert!(loaded.problems().is_empty());
        assert_eq!(effective.origin, Origin::UserFile);
        assert!(effective.value.is_secret("EXACT"));
        assert!(effective.value.is_secret("D8_ToKeN"));
        assert!(!effective.value.is_secret("D8_TOKEN_FILE"));
        assert!(!effective.value.is_secret("PREFIX_EXACT"));
        assert!(!effective.value.is_secret("CREDENTIAL"));
        assert!(effective.value.is_secret("å_region"));
        assert_eq!(
            loaded.secret_arg_patterns().value,
            SecretArgPatterns::User(vec!["credential".to_owned()])
        );
        assert!(!format!("{effective:?}").contains("*_token"));
    }
}

#[test]
fn invalid_user_env_patterns_mask_all_above_a_narrower_system_list() {
    for (extension, text, reason) in [
        (
            "toml",
            "[secrets]\nenv_patterns = []\n",
            ValueProblem::NotAllowed,
        ),
        (
            "toml",
            "[secrets]\nenv_patterns = [\"[fictional-invalid-glob\"]\n",
            ValueProblem::InvalidPattern { index: Some(0) },
        ),
        (
            "yaml",
            "secrets: {env_patterns: ['EXACT', 'Å_TOKEN']}\n",
            ValueProblem::InvalidPattern { index: Some(1) },
        ),
        (
            "yaml",
            "secrets: {env_patterns: ['']}\n",
            ValueProblem::EmptyItem { index: 0 },
        ),
        (
            "yaml",
            "secrets: {env_patterns: 3}\n",
            ValueProblem::WrongType,
        ),
        (
            "yaml",
            "secrets: {env_patterns: null}\n",
            ValueProblem::WrongType,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let system = system_file(root.path());
        let user = user_file(root.path(), extension);
        write_file(
            &system,
            "[secrets]\narg_patterns = [\"auth\"]\nenv_patterns = [\"*_TOKEN\"]\n",
        );

        let original = load_unix(root.path()).secret_env_patterns();
        assert_eq!(original.origin, Origin::SystemFile(system));
        assert!(!original.value.is_secret("AWS_REGION"));

        write_file(&user, text);
        let loaded = load_unix(root.path());
        let effective = loaded.secret_env_patterns();
        assert_eq!(effective.origin, Origin::BuiltIn);
        assert!(effective.value.is_secret("AWS_REGION"));
        assert!(effective.value.is_secret("D8_TOKEN"));
        assert_eq!(
            problem_places(&loaded),
            [(
                user,
                ProblemPlace::Key(Key::SecretEnvPatterns),
                ProblemKind::Value(reason)
            )]
        );
        for pattern in ["fictional-invalid-glob", "Å_TOKEN"] {
            assert!(!loaded.problems()[0].to_string().contains(pattern));
            assert!(!format!("{:?}", loaded.problems()[0]).contains(pattern));
        }
        assert_eq!(
            loaded.secret_arg_patterns().value,
            SecretArgPatterns::User(vec!["auth".to_owned()])
        );
    }
}

#[test]
fn the_first_declared_system_env_list_selects_the_policy() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let later = root.path().join("later");
    let env = SearchEnv {
        xdg_config_dirs: Some(std::env::join_paths([&first, &later]).unwrap()),
        ..unix_env(root.path())
    };
    write_file(
        &first.join("kubesmith/config.toml"),
        "[secrets]\nenv_patterns = []\n",
    );
    write_file(
        &later.join("kubesmith/config.toml"),
        "[secrets]\nenv_patterns = [\"*_TOKEN\"]\n",
    );
    let loaded = load(&env, Overrides::default()).unwrap();

    assert!(loaded.secret_env_patterns().value.is_secret("AWS_REGION"));
    assert_eq!(loaded.secret_env_patterns().origin, Origin::BuiltIn);

    write_file(
        &user_file(root.path(), "toml"),
        "[secrets]\nenv_patterns = [\"*_KEY\"]\n",
    );
    let effective = loaded.reload().unwrap().secret_env_patterns();

    assert_eq!(effective.origin, Origin::UserFile);
    assert!(!effective.value.is_secret("D8_TOKEN"));
    assert!(effective.value.is_secret("RPC_KEY"));
}

#[test]
fn system_value_applies_when_the_user_file_does_not_set_the_key() {
    let root = tempfile::tempdir().unwrap();
    let system = system_file(root.path());
    write_file(
        &system,
        "[files]\nmax_depth = 3\n[general]\nlanguage = \"de\"\n",
    );
    write_file(
        &user_file(root.path(), "toml"),
        "[general]\nlanguage = \"ru\"\n",
    );

    let loaded = load_unix(root.path());

    assert_eq!(loaded.max_depth().value, 3);
    assert_eq!(loaded.max_depth().origin, Origin::SystemFile(system));
    assert_eq!(
        loaded.language().value,
        LanguageSetting::Fixed(Language::Ru)
    );
    assert_eq!(loaded.language().origin, Origin::UserFile);
}

#[test]
fn first_xdg_folder_wins_over_later_system_folders() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    let env = SearchEnv {
        xdg_config_dirs: Some(std::env::join_paths([&first, &second]).unwrap()),
        ..unix_env(root.path())
    };
    write_file(
        &first.join("kubesmith/config.yaml"),
        "appearance: {mode: dark}\n",
    );
    write_file(
        &second.join("kubesmith/config.toml"),
        "[appearance]\nmode = \"light\"\n[files]\nread_only = true\n",
    );
    write_file(
        &root.path().join("etc-kubesmith/config.toml"),
        "[files]\nread_only = false\nmax_depth = 4\n",
    );

    let loaded = load(&env, Overrides::default()).unwrap();

    assert_eq!(loaded.theme().value, ThemeMode::Dark);
    assert_eq!(
        loaded.theme().origin,
        Origin::SystemFile(first.join("kubesmith/config.yaml"))
    );
    assert!(loaded.flag(Key::ReadOnly).value);
    assert_eq!(loaded.max_depth().value, 4);
}

#[test]
fn each_override_is_the_effective_value_and_is_marked() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[general]\nlanguage = \"en\"\n[appearance]\nmode = \"light\"\n\
         [files]\nread_only = false\nmax_depth = 2\nignore = [\"*.tmp\"]\n",
    );
    let overrides = Overrides::default()
        .with_language(Language::Ru)
        .with_theme(ThemeMode::Dark)
        .with_read_only(true)
        .with_max_depth(5)
        .unwrap()
        .with_extra_ignore(vec!["old-*".to_owned()])
        .unwrap();

    let loaded = load(&unix_env(root.path()), overrides).unwrap();

    assert_eq!(
        loaded.language(),
        Effective {
            value: LanguageSetting::Fixed(Language::Ru),
            origin: Origin::Override
        }
    );
    assert_eq!(loaded.theme().value, ThemeMode::Dark);
    assert!(loaded.flag(Key::ReadOnly).value);
    assert_eq!(loaded.max_depth().value, 5);
    let ignore = loaded.list(Key::Ignore);
    assert_eq!(ignore.value, ["*.tmp", "old-*"]);
    for key in [
        Key::Language,
        Key::ThemeMode,
        Key::ReadOnly,
        Key::MaxDepth,
        Key::Ignore,
    ] {
        assert!(loaded.value(key).is_overridden(), "{key}");
        assert!(loaded.is_overridden(key), "{key}");
        assert_eq!(loaded.stored(key).origin, Origin::UserFile, "{key}");
    }
    assert_eq!(
        loaded.stored(Key::Ignore).value,
        Some(Value::List(vec!["*.tmp".to_owned()]))
    );
    assert!(!loaded.is_overridden(Key::SourceFiles));
}

#[test]
fn extra_ignore_patterns_follow_a_list_of_a_lower_layer() {
    let root = tempfile::tempdir().unwrap();
    write_file(&system_file(root.path()), "[files]\nignore = [\"*.swp\"]\n");
    let overrides = Overrides::default()
        .with_extra_ignore(vec!["old-*".to_owned()])
        .unwrap();

    let loaded = load(&unix_env(root.path()), overrides).unwrap();

    assert_eq!(loaded.list(Key::Ignore).value, ["*.swp", "old-*"]);
}

#[test]
fn wrong_values_are_reported_and_the_next_layer_applies() {
    let root = tempfile::tempdir().unwrap();
    write_file(&system_file(root.path()), "[general]\nlanguage = \"de\"\n");
    for (extension, text) in [
        (
            "toml",
            "[general]\nlanguage = \"fr\"\n[files]\nmax_depth = -2\nbackup_patterns = [\"[z-a]\"]\nread_only = 1\n",
        ),
        (
            "yaml",
            "general: {language: fr}\nfiles:\n  max_depth: -2\n  backup_patterns: ['[z-a]']\n  read_only: 1\n",
        ),
    ] {
        let path = user_file(root.path(), extension);
        write_file(&path, text);

        let loaded = load_unix(root.path());

        assert_eq!(
            loaded.language().value,
            LanguageSetting::Fixed(Language::De),
            "{extension}"
        );
        assert_eq!(loaded.max_depth().value, 1);
        assert_eq!(
            loaded.list(Key::BackupPatterns).value,
            DEFAULT_BACKUP_PATTERNS
        );
        assert!(!loaded.flag(Key::ReadOnly).value);
        assert_eq!(
            problem_places(&loaded),
            [
                (
                    path.clone(),
                    ProblemPlace::Key(Key::Language),
                    ProblemKind::Value(ValueProblem::NotAllowed)
                ),
                (
                    path.clone(),
                    ProblemPlace::Key(Key::MaxDepth),
                    ProblemKind::Value(ValueProblem::NotAllowed)
                ),
                (
                    path.clone(),
                    ProblemPlace::Key(Key::BackupPatterns),
                    ProblemKind::Value(ValueProblem::InvalidPattern { index: Some(0) })
                ),
                (
                    path.clone(),
                    ProblemPlace::Key(Key::ReadOnly),
                    ProblemKind::Value(ValueProblem::WrongType)
                ),
            ],
            "{extension}"
        );
        assert!(loaded.can_save());
        std::fs::remove_file(&path).unwrap();
    }
}

#[test]
fn yaml_user_file_whose_root_is_not_a_mapping_cannot_be_saved() {
    for text in ["- a\n", "just text\n"] {
        let root = tempfile::tempdir().unwrap();
        let path = user_file(root.path(), "yaml");
        write_file(&path, text);

        let loaded = load_unix(root.path());

        assert_eq!(
            problem_places(&loaded),
            [(path, ProblemPlace::File, ProblemKind::RootNotMapping)],
            "{text:?}"
        );
        assert!(!loaded.can_save(), "{text:?}");
        let mut draft = Draft::new(loaded);
        draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();
        assert!(matches!(draft.save(), Err(SaveError::NotSaveable)));
    }
}

/// A user file in a folder without the search permission: the metadata read
/// fails with a permission error. The file stays the user file, so a save
/// cannot write a second user file in a later place.
#[cfg(unix)]
#[test]
fn file_behind_a_folder_without_search_permission_stays_the_user_file() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let path = user_file(root.path(), "toml");
    write_file(&path, "[general]\nlanguage = \"de\"\n");
    let later = root.path().join("home/.kubesmith.toml");
    write_file(&later, "[general]\nlanguage = \"es\"\n");
    let folder = path.parent().unwrap().to_path_buf();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o600)).unwrap();
    let restore = || {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    };
    if std::fs::metadata(&path).is_ok() {
        // The superuser ignores the folder permissions.
        restore();
        return;
    }

    let loaded = load_unix(root.path());
    let mut draft = Draft::new(loaded.clone());
    draft.set(Key::ReadOnly, Value::Bool(true)).unwrap();
    let save = draft.save();
    restore();

    assert_eq!(loaded.search().user.as_ref().unwrap().path, path);
    assert_eq!(
        problem_places(&loaded),
        [(
            path.clone(),
            ProblemPlace::File,
            ProblemKind::Read(ReadFailure::PermissionDenied)
        )]
    );
    assert!(!loaded.can_save());
    assert!(matches!(save, Err(SaveError::NotSaveable)));
    assert_eq!(loaded.language().value, LanguageSetting::System);
    assert_eq!(
        std::fs::read_to_string(&later).unwrap(),
        "[general]\nlanguage = \"es\"\n"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[general]\nlanguage = \"de\"\n"
    );
}

#[test]
fn broken_user_file_is_reported_and_cannot_be_saved() {
    let root = tempfile::tempdir().unwrap();
    let path = user_file(root.path(), "toml");
    write_file(&path, "[general");
    write_file(&system_file(root.path()), "[appearance]\nmode = \"dark\"\n");

    let loaded = load_unix(root.path());

    assert_eq!(
        problem_places(&loaded),
        [(
            path,
            ProblemPlace::Position { line: 1, column: 9 },
            ProblemKind::Syntax
        )]
    );
    assert!(!loaded.can_save());
    assert_eq!(loaded.theme().value, ThemeMode::Dark);
}

#[test]
fn unreadable_user_file_is_reported_and_cannot_be_saved() {
    let root = tempfile::tempdir().unwrap();
    let path = user_file(root.path(), "toml");
    std::fs::create_dir_all(&path).unwrap();

    let loaded = load_unix(root.path());

    assert_eq!(
        problem_places(&loaded),
        [(
            path,
            ProblemPlace::File,
            ProblemKind::Read(ReadFailure::NotRegularFile)
        )]
    );
    assert!(!loaded.can_save());
}

#[test]
fn broken_system_file_is_reported_and_skipped() {
    let root = tempfile::tempdir().unwrap();
    write_file(&system_file(root.path()), "a = [1,");

    let loaded = load_unix(root.path());

    assert_eq!(loaded.problems().len(), 1);
    assert_eq!(loaded.problems()[0].kind, ProblemKind::Syntax);
    assert!(loaded.can_save());
}

#[test]
fn missing_explicit_file_reads_as_empty_and_can_be_saved() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &root.path().join("home/.kubesmith.toml"),
        "[appearance]\nmode = \"dark\"\n",
    );
    let path = root.path().join("missing.yaml");

    let loaded = load(
        &unix_env(root.path()),
        Overrides::default().with_config(&path),
    )
    .unwrap();

    assert_eq!(loaded.theme().value, ThemeMode::System);
    assert_eq!(loaded.save_target().unwrap().path, path);
    assert_eq!(loaded.save_target().unwrap().format, Format::Yaml);
    assert!(loaded.can_save());
}

#[test]
fn save_target_without_a_file_is_the_config_home() {
    let root = tempfile::tempdir().unwrap();

    let loaded = load_unix(root.path());

    let target = loaded.save_target().unwrap();
    assert_eq!(target.path, user_file(root.path(), "toml"));
    assert_eq!(target.format, Format::Toml);

    let env = SearchEnv {
        home: None,
        ..unix_env(root.path())
    };
    let loaded = load(&env, Overrides::default()).unwrap();
    assert_eq!(loaded.save_target(), None);
    assert!(!loaded.can_save());
}

#[test]
fn home_prefix_of_paths_becomes_the_home_folder() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[sources]\nfiles = [\"~/.kube/dev\", \"/abs/prod\", \"~other/x\"]\nfolders = [\"~\\\\kube\"]\n",
    );

    let loaded = load_unix(root.path());

    let home = root.path().join("home");
    assert_eq!(
        loaded.paths(Key::SourceFiles).value,
        [
            home.join(".kube/dev"),
            PathBuf::from("/abs/prod"),
            PathBuf::from("~other/x")
        ]
    );
    assert_eq!(
        loaded.paths(Key::SourceFolders).value,
        [PathBuf::from("~\\kube")]
    );
    assert_eq!(
        loaded.list(Key::SourceFiles).value[0],
        "~/.kube/dev",
        "the stored text stays as written"
    );
}

#[test]
fn windows_home_prefix_takes_both_separators() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &root.path().join("roaming/kubesmith/config.toml"),
        "[sources]\nfolders = [\"~\\\\kube\", \"~/conf\"]\n",
    );

    let loaded = load(&windows_env(root.path()), Overrides::default()).unwrap();

    let home = root.path().join("profile");
    assert_eq!(
        loaded.paths(Key::SourceFolders).value,
        [home.join("kube"), home.join("conf")]
    );
}

#[test]
fn scan_options_use_the_effective_depth_and_patterns() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[files]\nmax_depth = 3\nbackup_patterns = [\"*.old\"]\nignore = [\"tmp-*\"]\n",
    );

    let options = load_unix(root.path()).scan_options();

    assert_eq!(options.max_depth, 3);
    assert!(options.backup_patterns.matches(Path::new("config.old")));
    assert!(!options.backup_patterns.matches(Path::new("config.bak")));
    assert!(options.ignore_patterns.matches(Path::new("tmp-1")));
    assert!(!options.ignore_patterns.matches(Path::new("config.old")));
}

#[test]
fn scan_options_ignore_the_settings_list_and_the_extra_patterns() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "[files]\nignore = [\"*.old\"]\n",
    );
    let overrides = Overrides::default()
        .with_extra_ignore(vec!["tmp-*".to_owned()])
        .unwrap();

    let options = load(&unix_env(root.path()), overrides)
        .unwrap()
        .scan_options();

    assert!(options.ignore_patterns.matches(Path::new("config.old")));
    assert!(options.ignore_patterns.matches(Path::new("tmp-1")));
    assert!(!options.ignore_patterns.matches(Path::new("config")));
}

#[test]
fn debug_output_holds_no_file_text() {
    let root = tempfile::tempdir().unwrap();
    write_file(
        &user_file(root.path(), "toml"),
        "# fictional-marker-text\n[sources]\nfiles = [\"/fictional-path-marker\"]\n",
    );

    let debug = format!("{:?}", load_unix(root.path()));

    assert!(!debug.contains("fictional-marker-text"), "{debug}");
    assert!(!debug.contains("fictional-path-marker"), "{debug}");
    assert!(debug.contains("SourceFiles"), "{debug}");
}

#[test]
fn reload_reads_the_new_text() {
    let root = tempfile::tempdir().unwrap();
    let path = user_file(root.path(), "toml");
    write_file(&path, "[appearance]\nmode = \"light\"\n");
    let loaded = load_unix(root.path());

    write_file(&path, "[appearance]\nmode = \"dark\"\n");
    let reloaded = loaded.reload().unwrap();

    assert_eq!(loaded.theme().value, ThemeMode::Light);
    assert_eq!(reloaded.theme().value, ThemeMode::Dark);
}
