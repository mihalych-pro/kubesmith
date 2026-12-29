//! Unit tests of the settings search.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::test_support::{unix_env, windows_env, write_file};
use super::*;

/// Create an empty file at `path` with its parent folders.
fn touch(path: &Path) {
    write_file(path, "");
}

/// Return the path of the user file of the search.
fn user_path(search: &Search) -> Option<&Path> {
    search.user.as_ref().map(|file| file.path.as_path())
}

/// Return the state of `path` in the report.
fn state_of(search: &Search, path: &Path) -> Option<FileState> {
    search
        .places
        .iter()
        .flat_map(|place| &place.files)
        .find(|file| file.path == path)
        .map(|file| file.state)
}

#[test]
fn no_file_gives_no_user_file_and_the_config_home_for_a_new_file() {
    let root = tempfile::tempdir().unwrap();
    let env = unix_env(root.path());

    let search = search(&env, &Overrides::default()).unwrap();

    assert_eq!(search.user, None);
    assert!(search.system.is_empty());
    let config_home = root.path().join("home/.config/kubesmith");
    assert_eq!(search.new_file, Some(config_home.join("config.toml")));
    let kinds: Vec<PlaceKind> = search.places.iter().map(|place| place.kind).collect();
    assert_eq!(
        kinds,
        [
            PlaceKind::Portable,
            PlaceKind::ConfigHome,
            PlaceKind::Home,
            PlaceKind::System,
            PlaceKind::System,
        ]
    );
    assert!(
        search
            .places
            .iter()
            .flat_map(|place| &place.files)
            .all(|file| file.state == FileState::NotFound)
    );
}

#[test]
fn each_place_wins_over_the_places_after_it() {
    let root = tempfile::tempdir().unwrap();
    let env = SearchEnv {
        config_env: Some(root.path().join("env.toml").into_os_string()),
        ..unix_env(root.path())
    };
    let flag = root.path().join("flag.yaml");
    let portable = root.path().join("bin/kubesmith.toml");
    let config_home = root.path().join("home/.config/kubesmith/config.toml");
    let home = root.path().join("home/.kubesmith.toml");
    for path in [&portable, &config_home, &home] {
        touch(path);
    }
    let with_flag = Overrides::default().with_config(&flag);

    let found = search(&env, &with_flag).unwrap();
    assert_eq!(user_path(&found), Some(flag.as_path()));
    assert_eq!(found.user.unwrap().format, Format::Yaml);

    let found = search(&env, &Overrides::default()).unwrap();
    assert_eq!(
        user_path(&found),
        Some(root.path().join("env.toml").as_path())
    );

    let env = SearchEnv {
        config_env: None,
        ..env
    };
    for (expected, next) in [(&portable, &config_home), (&config_home, &home)] {
        let found = search(&env, &Overrides::default()).unwrap();
        assert_eq!(user_path(&found), Some(expected.as_path()));
        assert_eq!(found.new_file, None);
        assert_eq!(state_of(&found, next), Some(FileState::NotUsed));
        std::fs::remove_file(expected).unwrap();
    }
    let found = search(&env, &Overrides::default()).unwrap();
    assert_eq!(user_path(&found), Some(home.as_path()));
    assert_eq!(found.user.unwrap().place, PlaceKind::Home);
}

#[test]
fn explicit_path_is_the_user_file_even_when_it_is_missing() {
    let root = tempfile::tempdir().unwrap();
    let env = unix_env(root.path());
    let home = root.path().join("home/.kubesmith.toml");
    touch(&home);
    let flag = root.path().join("missing/settings.toml");

    let found = search(&env, &Overrides::default().with_config(&flag)).unwrap();

    let user = found.user.as_ref().unwrap();
    assert_eq!(user.path, flag);
    assert_eq!(user.place, PlaceKind::ConfigFlag);
    assert_eq!(state_of(&found, &flag), Some(FileState::Used));
    assert_eq!(state_of(&found, &home), Some(FileState::NotUsed));
}

#[test]
fn flag_wins_over_the_environment_path() {
    let root = tempfile::tempdir().unwrap();
    let env_path = root.path().join("env.json");
    let env = SearchEnv {
        config_env: Some(env_path.clone().into_os_string()),
        ..unix_env(root.path())
    };
    let flag = root.path().join("flag.toml");

    let found = search(&env, &Overrides::default().with_config(&flag)).unwrap();

    assert_eq!(user_path(&found), Some(flag.as_path()));
    assert_eq!(state_of(&found, &env_path), Some(FileState::NotUsed));
}

#[test]
fn empty_environment_values_count_as_not_set() {
    let root = tempfile::tempdir().unwrap();
    let env = SearchEnv {
        config_env: Some(OsString::new()),
        xdg_config_home: Some(OsString::new()),
        ..unix_env(root.path())
    };
    let config_home = root.path().join("home/.config/kubesmith/config.toml");
    touch(&config_home);

    let found = search(&env, &Overrides::default()).unwrap();

    assert_eq!(user_path(&found), Some(config_home.as_path()));
}

#[test]
fn empty_home_counts_as_no_home() {
    let root = tempfile::tempdir().unwrap();
    let env = SearchEnv {
        home: Some(PathBuf::new()),
        executable: None,
        ..unix_env(root.path())
    };

    let found = search(&env, &Overrides::default()).unwrap();

    assert_eq!(found.new_file, None);
    assert!(
        found
            .places
            .iter()
            .all(|place| place.kind == PlaceKind::System)
    );
}

#[test]
fn toml_wins_over_yaml_and_yaml_over_yml_in_one_place() {
    let root = tempfile::tempdir().unwrap();
    let env = unix_env(root.path());
    let folder = root.path().join("home/.config/kubesmith");
    let (toml, yaml, yml) = (
        folder.join("config.toml"),
        folder.join("config.yaml"),
        folder.join("config.yml"),
    );
    for path in [&toml, &yaml, &yml] {
        touch(path);
    }

    let found = search(&env, &Overrides::default()).unwrap();
    assert_eq!(user_path(&found), Some(toml.as_path()));
    assert_eq!(state_of(&found, &yaml), Some(FileState::Ignored));
    assert_eq!(state_of(&found, &yml), Some(FileState::Ignored));

    std::fs::remove_file(&toml).unwrap();
    let found = search(&env, &Overrides::default()).unwrap();
    assert_eq!(user_path(&found), Some(yaml.as_path()));
    assert_eq!(found.user.as_ref().unwrap().format, Format::Yaml);
    assert_eq!(state_of(&found, &toml), Some(FileState::NotFound));
    assert_eq!(state_of(&found, &yml), Some(FileState::Ignored));
}

#[test]
fn place_wins_over_format() {
    let root = tempfile::tempdir().unwrap();
    let env = unix_env(root.path());
    let yml = root.path().join("home/.config/kubesmith/config.yml");
    let home = root.path().join("home/.kubesmith.toml");
    touch(&yml);
    touch(&home);

    let found = search(&env, &Overrides::default()).unwrap();

    assert_eq!(user_path(&found), Some(yml.as_path()));
    assert_eq!(state_of(&found, &home), Some(FileState::NotUsed));
}

#[test]
fn report_lists_earlier_places_as_not_found() {
    let root = tempfile::tempdir().unwrap();
    let env = unix_env(root.path());
    let yaml = root.path().join("home/.kubesmith.yaml");
    touch(&yaml);

    let found = search(&env, &Overrides::default()).unwrap();

    assert_eq!(user_path(&found), Some(yaml.as_path()));
    for place in &found.places[..2] {
        assert!(
            place
                .files
                .iter()
                .all(|file| file.state == FileState::NotFound)
        );
    }
    assert_eq!(state_of(&found, &yaml), Some(FileState::Used));
}

#[test]
fn explicit_path_with_another_extension_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("settings.json");
    let expected = SearchError::UnsupportedExtension { path: path.clone() };

    let from_flag = search(
        &unix_env(root.path()),
        &Overrides::default().with_config(&path),
    );
    let env = SearchEnv {
        config_env: Some(path.clone().into_os_string()),
        ..unix_env(root.path())
    };
    let from_env = search(&env, &Overrides::default());

    assert_eq!(from_flag, Err(expected.clone()));
    assert_eq!(from_env, Err(expected.clone()));
    let message = expected.to_string();
    assert!(message.contains("settings.json"), "{message}");
    assert!(message.contains(".toml, .yaml or .yml"), "{message}");
    let no_extension = root.path().join("settings");
    assert!(
        search(
            &unix_env(root.path()),
            &Overrides::default().with_config(no_extension)
        )
        .is_err()
    );
}

#[test]
fn explicit_extension_ignores_ascii_case() {
    let root = tempfile::tempdir().unwrap();
    for (name, format) in [("A.TOML", Format::Toml), ("b.Yml", Format::Yaml)] {
        let found = search(
            &unix_env(root.path()),
            &Overrides::default().with_config(root.path().join(name)),
        )
        .unwrap();
        assert_eq!(found.user.unwrap().format, format);
    }
}

#[test]
fn explicit_path_that_is_a_folder_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("settings.toml");
    std::fs::create_dir(&folder).unwrap();

    let result = search(
        &unix_env(root.path()),
        &Overrides::default().with_config(&folder),
    );

    assert_eq!(result, Err(SearchError::IsDirectory { path: folder }));
}

#[test]
fn file_that_cannot_be_read_stays_the_user_file() {
    let root = tempfile::tempdir().unwrap();
    let env = unix_env(root.path());
    let folder_as_file = root.path().join("home/.config/kubesmith/config.toml");
    std::fs::create_dir_all(&folder_as_file).unwrap();
    touch(&root.path().join("home/.kubesmith.toml"));

    let found = search(&env, &Overrides::default()).unwrap();

    assert_eq!(user_path(&found), Some(folder_as_file.as_path()));
}

#[test]
fn absolute_config_home_is_used() {
    let root = tempfile::tempdir().unwrap();
    let xdg = root.path().join("xdg-home");
    let env = SearchEnv {
        xdg_config_home: Some(xdg.clone().into_os_string()),
        ..unix_env(root.path())
    };
    touch(&root.path().join("home/.config/kubesmith/config.toml"));

    let found = search(&env, &Overrides::default()).unwrap();

    assert_eq!(user_path(&found), None);
    assert_eq!(
        found.new_file,
        Some(xdg.join("kubesmith").join("config.toml"))
    );
}

#[test]
fn relative_config_home_is_ignored() {
    let root = tempfile::tempdir().unwrap();
    let env = SearchEnv {
        xdg_config_home: Some(OsString::from("rel/config")),
        ..unix_env(root.path())
    };

    let found = search(&env, &Overrides::default()).unwrap();

    assert_eq!(
        found.new_file,
        Some(root.path().join("home/.config/kubesmith/config.toml"))
    );
}

#[test]
fn system_places_follow_xdg_config_dirs_and_skip_relative_entries() {
    let root = tempfile::tempdir().unwrap();
    let (first, second) = (root.path().join("first"), root.path().join("second"));
    let dirs =
        std::env::join_paths([first.as_path(), Path::new("relative"), second.as_path()]).unwrap();
    let env = SearchEnv {
        xdg_config_dirs: Some(dirs),
        ..unix_env(root.path())
    };
    let system_files = [
        second.join("kubesmith/config.toml"),
        first.join("kubesmith/config.yaml"),
        root.path().join("etc-kubesmith/config.yml"),
    ];
    for path in &system_files {
        touch(path);
    }

    let found = search(&env, &Overrides::default()).unwrap();

    let paths: Vec<&Path> = found
        .system
        .iter()
        .map(|file| file.path.as_path())
        .collect();
    assert_eq!(
        paths,
        [
            system_files[1].as_path(),
            system_files[0].as_path(),
            system_files[2].as_path()
        ]
    );
    assert!(
        found
            .places
            .iter()
            .flat_map(|place| &place.files)
            .all(|file| !file.path.starts_with("relative"))
    );
}

#[test]
fn xdg_config_dirs_default_is_etc_xdg() {
    let root = tempfile::tempdir().unwrap();
    let env = SearchEnv {
        xdg_config_dirs: None,
        ..unix_env(root.path())
    };

    let found = search(&env, &Overrides::default()).unwrap();

    let system: Vec<&Path> = found
        .places
        .iter()
        .filter(|place| place.kind == PlaceKind::System)
        .map(|place| place.files[0].path.as_path())
        .collect();
    assert_eq!(
        system,
        [
            Path::new("/etc/xdg/kubesmith/config.toml"),
            root.path().join("etc-kubesmith/config.toml").as_path()
        ]
    );
}

#[test]
fn windows_rules_use_appdata_the_home_folder_and_programdata() {
    let root = tempfile::tempdir().unwrap();
    let env = SearchEnv {
        xdg_config_home: Some(root.path().join("xdg").into_os_string()),
        xdg_config_dirs: Some(root.path().join("xdg-dirs").into_os_string()),
        system_folder: Some(root.path().join("etc")),
        ..windows_env(root.path())
    };
    let appdata = root.path().join("roaming/kubesmith/config.toml");
    let home = root.path().join("profile/.kubesmith.yaml");
    let system = root.path().join("programdata/kubesmith/config.toml");
    for path in [&home, &system] {
        touch(path);
    }
    touch(&root.path().join("xdg/kubesmith/config.toml"));
    touch(&root.path().join("xdg-dirs/kubesmith/config.toml"));
    touch(&root.path().join("etc/config.toml"));

    let found = search(&env, &Overrides::default()).unwrap();
    assert_eq!(user_path(&found), Some(home.as_path()));
    assert_eq!(state_of(&found, &appdata), Some(FileState::NotFound));
    let system_paths: Vec<&Path> = found
        .system
        .iter()
        .map(|file| file.path.as_path())
        .collect();
    assert_eq!(system_paths, [system.as_path()]);

    touch(&appdata);
    let found = search(&env, &Overrides::default()).unwrap();
    assert_eq!(user_path(&found), Some(appdata.as_path()));
    assert_eq!(found.user.unwrap().place, PlaceKind::ConfigHome);
}

#[test]
fn windows_new_file_goes_to_appdata() {
    let root = tempfile::tempdir().unwrap();

    let found = search(&windows_env(root.path()), &Overrides::default()).unwrap();

    assert_eq!(
        found.new_file,
        Some(root.path().join("roaming/kubesmith/config.toml"))
    );
    let env = SearchEnv {
        appdata: None,
        ..windows_env(root.path())
    };
    assert_eq!(search(&env, &Overrides::default()).unwrap().new_file, None);
}

#[test]
fn portable_file_is_used_only_when_it_exists() {
    let root = tempfile::tempdir().unwrap();
    let env = unix_env(root.path());
    let portable = root.path().join("bin/kubesmith.yml");

    let found = search(&env, &Overrides::default()).unwrap();
    assert_eq!(state_of(&found, &portable), Some(FileState::NotFound));
    assert_eq!(
        found.new_file,
        Some(root.path().join("home/.config/kubesmith/config.toml"))
    );

    touch(&portable);
    let found = search(&env, &Overrides::default()).unwrap();
    assert_eq!(user_path(&found), Some(portable.as_path()));
    assert_eq!(found.user.unwrap().place, PlaceKind::Portable);
}
