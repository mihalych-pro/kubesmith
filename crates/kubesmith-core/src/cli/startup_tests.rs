//! Unit tests of the start-up combination: overrides, sources and scan
//! options. Each test keeps the settings in a temporary folder, so no test
//! reads the real home.

use std::path::{Path, PathBuf};

use clap::Parser;

use super::{GuiArgs, KubesmithArgs};
use crate::discovery::{Origin as SourceOrigin, discover_groups};
use crate::schema::Language;
use crate::settings::{
    self, Key, LanguageSetting, Loaded, Origin, Overrides, Platform, SearchEnv, ThemeMode,
};

/// A temporary home with an optional user settings file.
struct Home {
    root: tempfile::TempDir,
}

impl Home {
    /// Create a home. With `settings`, write it to the user file
    /// `~/.config/kubesmith/config.toml`.
    fn new(settings: Option<&str>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = Self { root };
        if let Some(text) = settings {
            let path = home.settings_file();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        home
    }

    fn path(&self) -> PathBuf {
        self.root.path().join("home")
    }

    fn settings_file(&self) -> PathBuf {
        self.path().join(".config/kubesmith/config.toml")
    }

    /// Return a Unix environment with every folder inside the root.
    fn env(&self) -> SearchEnv {
        SearchEnv {
            home: Some(self.path()),
            xdg_config_dirs: Some(self.root.path().join("xdg-dirs").into_os_string()),
            system_folder: None,
            ..SearchEnv::new(Platform::Unix)
        }
    }

    /// Load the settings with the overrides of `args`.
    fn load(&self, args: &KubesmithArgs) -> Loaded {
        settings::load(&self.env(), args.common.overrides().unwrap()).unwrap()
    }
}

/// Parse `list` as the arguments of `kubesmith` after the program name.
fn parse(list: &[&str]) -> KubesmithArgs {
    KubesmithArgs::try_parse_from(std::iter::once("kubesmith").chain(list.iter().copied())).unwrap()
}

/// Parse `list` as paths and flags.
fn parse_paths(list: &[&Path]) -> KubesmithArgs {
    KubesmithArgs::try_parse_from(
        std::iter::once(Path::new("kubesmith"))
            .chain(list.iter().copied())
            .map(Path::as_os_str),
    )
    .unwrap()
}

#[test]
fn both_local_parsers_discover_additive_sources_in_order() {
    let home = Home::new(Some(
        "[sources]\nfiles = [\"~/work/settings-config\"]\nfolders = [\"~/work/settings-folder\"]\n",
    ));
    let root = home.root.path();
    let default = home.path().join(".kube/config");
    let settings = home.path().join("work/settings-config");
    let settings_folder = home.path().join("work/settings-folder/config");
    let env = root.join("env-config");
    let first = root.join("first.yaml");
    let second = root.join("second.yaml");
    let missing = root.join("missing.yaml");
    let team = root.join("team/config");
    let ops = root.join("ops/config");
    for path in [
        &default,
        &settings,
        &settings_folder,
        &env,
        &first,
        &second,
        &team,
        &ops,
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "kind: Config\n").unwrap();
    }
    let args = [
        Path::new("-f"),
        &first,
        team.parent().unwrap(),
        &missing,
        Path::new("--dir"),
        ops.parent().unwrap(),
        Path::new("--file"),
        &second,
    ];
    let terminal = parse_paths(&args);
    let desktop = GuiArgs::try_parse_from(
        std::iter::once(Path::new("kubesmith-gui"))
            .chain(args)
            .map(Path::as_os_str),
    )
    .unwrap();
    let expected = vec![
        (default, SourceOrigin::DefaultFile),
        (settings, SourceOrigin::File),
        (settings_folder, SourceOrigin::Folder),
        (env.clone(), SourceOrigin::KubeconfigEnv),
        (first, SourceOrigin::File),
        (missing, SourceOrigin::File),
        (second, SourceOrigin::File),
        (team, SourceOrigin::Folder),
        (ops, SourceOrigin::Folder),
    ];
    for common in [terminal.common, desktop.common] {
        let loaded = settings::load(&home.env(), common.overrides().unwrap()).unwrap();
        let groups = common.source_groups(
            &loaded,
            Some(std::env::join_paths([&env]).unwrap()),
            Some(home.path()),
        );
        let sources: Vec<_> = discover_groups(&groups, &common.scan_options(&loaded))
            .into_iter()
            .map(|found| (found.path, found.origin))
            .collect();
        assert_eq!(sources, expected);
    }
}

#[test]
fn positional_alias_before_file_flag_keeps_its_spelling() {
    let home = Home::new(None);
    let root = home.root.path();
    std::fs::create_dir(root.join("child")).unwrap();
    let file = root.join("config.saved");
    let alias = root.join("child/../config.saved");
    std::fs::write(&file, "kind: Config\n").unwrap();
    let args = [&alias, Path::new("-f"), &file];
    let desktop = GuiArgs::try_parse_from(
        std::iter::once(Path::new("kubesmith-gui"))
            .chain(args)
            .map(Path::as_os_str),
    )
    .unwrap();
    for common in [parse_paths(&args).common, desktop.common] {
        let loaded = settings::load(&home.env(), common.overrides().unwrap()).unwrap();
        let groups = common.source_groups(&loaded, None, None);
        let found = discover_groups(&groups, &common.scan_options(&loaded));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, alias);
        assert_eq!(found[0].origin, SourceOrigin::File);
    }
}

#[test]
fn depth_comes_from_the_settings() {
    let home = Home::new(Some("[files]\nmax_depth = 2\n"));
    let args = parse(&["-d", "team"]);

    assert_eq!(args.common.scan_options(&home.load(&args)).max_depth, 2);
}

#[test]
fn max_depth_flag_overrides_the_settings() {
    let home = Home::new(Some("[files]\nmax_depth = 2\n"));
    let args = parse(&["-d", "team", "--max-depth", "3"]);

    assert_eq!(args.common.scan_options(&home.load(&args)).max_depth, 3);
}

#[test]
fn recursive_alone_removes_the_depth_limit() {
    let home = Home::new(Some("[files]\nmax_depth = 2\n"));
    let args = parse(&["-d", "team", "--recursive"]);

    assert_eq!(
        args.common.scan_options(&home.load(&args)).max_depth,
        usize::MAX
    );
}

#[test]
fn recursive_with_max_depth_keeps_the_limit() {
    let home = Home::new(None);
    let args = parse(&["-d", "team", "--recursive", "--max-depth", "3"]);

    assert_eq!(args.common.scan_options(&home.load(&args)).max_depth, 3);
}

#[test]
fn ignore_flags_follow_the_settings_patterns() {
    let home = Home::new(Some("[files]\nignore = [\"*.old\"]\n"));
    let args = parse(&["-d", "team", "--ignore", "tmp-*", "--ignore", "old-*"]);
    let loaded = home.load(&args);

    let options = args.common.scan_options(&loaded);

    assert_eq!(loaded.list(Key::Ignore).value, ["*.old", "tmp-*", "old-*"]);
    for name in ["config.old", "tmp-1", "old-2025"] {
        assert!(options.ignore_patterns.matches(Path::new(name)), "{name}");
    }
    assert!(!options.ignore_patterns.matches(Path::new("config")));
}

#[test]
fn no_flag_gives_no_override() {
    assert_eq!(parse(&[]).common.overrides().unwrap(), Overrides::default());
    assert_eq!(
        parse(&["-f", "a.yaml", "--recursive"])
            .common
            .overrides()
            .unwrap(),
        Overrides::default()
    );
}

#[test]
fn flags_give_their_overrides() {
    let overrides = parse(&[
        "--lang",
        "ru",
        "--theme",
        "dark",
        "--read-only",
        "--max-depth",
        "4",
        "--ignore",
        "tmp-*",
        "--config",
        "/fictional/settings.toml",
    ])
    .common
    .overrides()
    .unwrap();

    assert_eq!(overrides.language(), Some(Language::Ru));
    assert_eq!(overrides.theme(), Some(ThemeMode::Dark));
    assert_eq!(overrides.read_only(), Some(true));
    assert_eq!(overrides.max_depth(), Some(4));
    assert_eq!(overrides.extra_ignore(), ["tmp-*"]);
    assert_eq!(
        overrides.config(),
        Some(Path::new("/fictional/settings.toml"))
    );
}

#[test]
fn language_flag_overrides_the_user_file_and_keeps_it() {
    let text = "[general]\nlanguage = \"en\"\n";
    let home = Home::new(Some(text));
    let args = parse(&["--lang", "ru"]);

    let loaded = home.load(&args);

    let language = loaded.language();
    assert_eq!(language.value, LanguageSetting::Fixed(Language::Ru));
    assert_eq!(language.origin, Origin::Override);
    assert_eq!(std::fs::read_to_string(home.settings_file()).unwrap(), text);
}

#[test]
fn config_flag_selects_the_settings_file() {
    let home = Home::new(None);
    let other = home.root.path().join("other.toml");
    std::fs::write(&other, "[appearance]\nmode = \"light\"\n").unwrap();
    let args = parse_paths(&[Path::new("--config"), &other]);

    let loaded = home.load(&args);

    assert_eq!(loaded.theme().value, ThemeMode::Light);
    assert_eq!(loaded.theme().origin, Origin::UserFile);
}

#[test]
fn server_storage_uses_only_existing_folders_in_local_order() {
    use crate::files::server_storage::ServerStorage;
    use std::fs;

    let home = Home::new(Some(
        "[sources]\nfolders = ['~/team', '~/missing']\nfiles = ['~/secret']\n[files]\nignore = ['*.old']\nmax_depth = 2\n",
    ));
    for folder in [
        ".kube", "team", "one", "two", "three", "secret", "env", "team/sub",
    ] {
        fs::create_dir_all(home.path().join(folder)).unwrap();
    }
    for file in [
        "positional",
        ".kube/config",
        "team/x.old",
        "team/tmp-file",
        "team/sub/config",
        "env/config",
        "secret/config",
    ] {
        fs::write(home.path().join(file), "kind: Config\n").unwrap();
    }
    let args = parse_paths(&[
        Path::new("-d"),
        &home.path().join("one"),
        Path::new("--web"),
        &home.path().join("positional"),
        &home.path().join("two"),
        Path::new("--dir"),
        &home.path().join("team/sub/.."),
        Path::new("--dir"),
        &home.path().join("three"),
        Path::new("--ignore"),
        Path::new("tmp-*"),
    ]);
    let loaded = home.load(&args);
    let groups = args.common.source_groups(
        &loaded,
        Some(home.path().join("env").into_os_string()),
        Some(home.path()),
    );
    let storage = ServerStorage::new(&groups, args.common.scan_options(&loaded));
    let labels: Vec<_> = storage
        .folders()
        .into_iter()
        .map(|(_, label)| label)
        .collect();
    assert_eq!(labels, [".kube", "team", "one", "two", "three"]);
    let files = storage.files().unwrap();
    assert_eq!(
        files.iter().map(|file| file.folder()).collect::<Vec<_>>(),
        [0, 1]
    );
    assert!(!home.path().join("missing").exists());
    assert!(storage.review(1, "tmp-upload").is_err());
    assert!(storage.review(1, "upload.old").is_err());
}
