use super::*;
use crate::host::HostInputs;
use kubesmith_core::{
    schema::Language,
    settings::{LanguageSetting, PlaceKind},
};

#[test]
fn host_uses_flag_settings_and_reuses_the_effective_load_for_ordered_sources() {
    let folder = Folder::new();
    let home_file = folder.write("home/.kube/config", CONFIG);
    let configured = folder.write("home/settings/source", CONFIG);
    let env_file = folder.write("env/config", CONFIG);
    let positional = folder.write("cli/positional", CONFIG);
    let explicit = folder.write("cli/explicit", CONFIG);
    let scanned = folder.write("scan/deep/config", CONFIG);
    folder.write("scan/deep/config.skip", CONFIG);
    let config = folder.write(
        "explicit.toml",
        "[sources]\nfiles = ['~/settings/source']\n[files]\nmax_depth = 0\n",
    );
    let mut search = folder.env();
    search.config_env = Some(folder.path("ignored.json").into_os_string());
    let args = CommonArgs {
        config: Some(config.clone()),
        max_depth: Some(2),
        lang: Some(Language::De),
        ignore: vec!["*.skip".into()],
        paths: CliPaths(vec![
            CliPath::Positional(positional.clone()),
            CliPath::File(explicit.clone()),
            CliPath::Folder(folder.path("scan")),
        ]),
        ..Default::default()
    };
    let loaded = HostInputs::new(args, search, Some(env_file.clone().into_os_string()))
        .load()
        .unwrap();
    let chosen = loaded.settings().search().user.as_ref().unwrap();
    assert_eq!(chosen.place, PlaceKind::ConfigFlag);
    assert_eq!(chosen.path, config);
    assert_eq!(
        loaded.settings().language().value,
        LanguageSetting::Fixed(Language::De)
    );
    assert_eq!(
        loaded.settings().problems()[0].place,
        settings::ProblemPlace::Key(Key::MaxDepth)
    );

    // Replace the file after the host load.
    fs::write(&config, "[sources]\nfiles = ['lost']\n").unwrap();
    let OwnerStart::LoadedLocal { settings, inputs } = loaded.into_owner_start() else {
        panic!("loaded host inputs are required");
    };
    let prepared = PreparedLocal::from_loaded(settings, inputs);
    assert_eq!(prepared.scan_options().max_depth, 2);
    let paths: Vec<_> =
        discovery::discover_groups(prepared.source_groups(), prepared.scan_options())
            .into_iter()
            .map(|source| source.path)
            .collect();
    assert_eq!(
        paths,
        [
            home_file, configured, env_file, positional, explicit, scanned
        ]
    );
}

#[test]
fn portable_settings_use_the_same_namespace_for_both_executable_names() {
    let folder = Folder::new();
    let portable = folder.write("bin/kubesmith.toml", "[general]\nlanguage = 'es'\n");
    let other = folder.write("other/kubesmith.toml", "[general]\nlanguage = 'ru'\n");
    for (binary, config, language) in [
        ("bin/kubesmith", &portable, Language::Es),
        ("bin/kubesmith-gui", &portable, Language::Es),
        ("other/kubesmith-gui", &other, Language::Ru),
    ] {
        let search = SearchEnv {
            executable: Some(folder.path(binary)),
            ..folder.env()
        };
        let loaded = HostInputs::new(CommonArgs::default(), search, None)
            .load()
            .unwrap();
        let selected = loaded.settings().search().user.as_ref().unwrap();
        assert_eq!(selected.place, PlaceKind::Portable);
        assert_eq!(&selected.path, config);
        assert_eq!(
            loaded.settings().language().value,
            LanguageSetting::Fixed(language)
        );
    }
}

#[test]
fn host_preserves_the_typed_usage_error_for_an_invalid_explicit_path() {
    let folder = Folder::new();
    let invalid = folder.path("wrong.json");
    let search = SearchEnv {
        config_env: Some(invalid.clone().into_os_string()),
        ..folder.env()
    };
    let result = HostInputs::new(CommonArgs::default(), search, None).load();
    assert!(
        matches!(result, Err(PreparationError::Settings(settings::SearchError::UnsupportedExtension { path })) if path == invalid)
    );
}
