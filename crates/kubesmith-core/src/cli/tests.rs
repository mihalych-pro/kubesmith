//! Unit tests of the argument definition: flags, values and usage errors.

use std::ffi::OsString;

use clap::error::ErrorKind;
use clap::{CommandFactory, FromArgMatches, Parser};

use super::*;

/// Parse `list` as the arguments of `kubesmith` after the program name.
fn kubesmith(list: &[&str]) -> Result<KubesmithArgs, clap::Error> {
    KubesmithArgs::try_parse_from(std::iter::once("kubesmith").chain(list.iter().copied()))
}

/// Parse `list` as the arguments of `kubesmith-gui` after the program name.
fn gui(list: &[&str]) -> Result<GuiArgs, clap::Error> {
    GuiArgs::try_parse_from(std::iter::once("kubesmith-gui").chain(list.iter().copied()))
}

/// Parse `list` for `kubesmith` and return the error. Fail the test when the
/// line parses.
fn usage_error(list: &[&str]) -> clap::Error {
    match kubesmith(list) {
        Ok(args) => panic!("expected a usage error for {list:?}, got {args:?}"),
        Err(error) => error,
    }
}

#[test]
fn no_arguments_give_the_terminal_mode_with_no_flags() {
    let args = kubesmith(&[]).unwrap();
    assert!(!args.web);
    assert!(!args.mcp);
    assert_eq!(args.common, CommonArgs::default());
    assert_eq!(args.listen, None);
    assert_eq!(args.mcp_listen, None);
    assert!(args.allowed_hosts.is_empty());
    assert_eq!(args.web_password, None);
}

#[test]
fn web_password_parses_for_web_and_network_mcp() {
    let web = kubesmith(&["--web-password", "fictional-pass", "--web"]).unwrap();
    assert_eq!(web.web_password.as_deref(), Some("fictional-pass"));

    let mcp = kubesmith(&["--web-password", "fictional-pass", "--mcp-listen"]).unwrap();
    assert_eq!(mcp.web_password.as_deref(), Some("fictional-pass"));
}

#[test]
fn web_password_without_an_http_mode_is_rejected() {
    let args = kubesmith(&["--web-password", "fictional-pass"]).unwrap();
    assert_eq!(
        args.validate_modes(),
        Err("--web-password requires --web or --mcp-listen")
    );
}

#[test]
fn every_common_flag_parses_in_both_applications() {
    let line = [
        "-f",
        "a.yaml",
        "--file",
        "b.yaml",
        "-d",
        "team",
        "--dir",
        "ops",
        "one",
        "two",
        "--recursive",
        "--max-depth",
        "3",
        "--ignore",
        "old-*",
        "--ignore",
        "*.tmp",
        "--read-only",
        "--lang",
        "de",
        "--theme",
        "dark",
        "--config",
        "/fictional/settings.toml",
    ];
    let expected = CommonArgs {
        paths: CliPaths(vec![
            CliPath::File("a.yaml".into()),
            CliPath::File("b.yaml".into()),
            CliPath::Folder("team".into()),
            CliPath::Folder("ops".into()),
            CliPath::Positional("one".into()),
            CliPath::Positional("two".into()),
        ]),
        recursive: true,
        max_depth: Some(3),
        ignore: vec!["old-*".to_owned(), "*.tmp".to_owned()],
        read_only: true,
        lang: Some(Language::De),
        theme: Some(ThemeMode::Dark),
        config: Some(PathBuf::from("/fictional/settings.toml")),
    };
    assert_eq!(kubesmith(&line).unwrap().common, expected);
    assert_eq!(gui(&line).unwrap().common, expected);
}

#[test]
fn path_matches_preserve_spellings_and_the_positional_boundary() {
    let args = [
        "bin",
        "first",
        "-f",
        "short",
        "-d",
        "team",
        "middle",
        "--file=long",
        "--dir=ops",
        "-f=repeat",
        "--",
        "--file",
        "-d",
    ];
    let expected = CliPaths(vec![
        CliPath::Positional("first".into()),
        CliPath::File("short".into()),
        CliPath::Folder("team".into()),
        CliPath::Positional("middle".into()),
        CliPath::File("long".into()),
        CliPath::Folder("ops".into()),
        CliPath::File("repeat".into()),
        CliPath::Positional("--file".into()),
        CliPath::Positional("-d".into()),
    ]);
    let mut tui_matches = KubesmithArgs::command().try_get_matches_from(args).unwrap();
    let mut gui_matches = GuiArgs::command().try_get_matches_from(args).unwrap();
    for paths in [
        KubesmithArgs::try_parse_from(args).unwrap().common.paths,
        GuiArgs::try_parse_from(args).unwrap().common.paths,
        KubesmithArgs::from_arg_matches(&tui_matches)
            .unwrap()
            .common
            .paths,
        GuiArgs::from_arg_matches(&gui_matches)
            .unwrap()
            .common
            .paths,
        KubesmithArgs::from_arg_matches_mut(&mut tui_matches)
            .unwrap()
            .common
            .paths,
        GuiArgs::from_arg_matches_mut(&mut gui_matches)
            .unwrap()
            .common
            .paths,
    ] {
        assert_eq!(paths, expected);
    }
}

#[test]
fn updating_paths_replaces_supplied_kinds_in_update_order() {
    let mut tui = kubesmith(&["old-pos", "-f", "old-file", "-d", "old-dir"]).unwrap();
    let mut desktop = gui(&["old-pos", "-f", "old-file", "-d", "old-dir"]).unwrap();
    let update = ["bin", "new-pos", "--file=new-file", "--", "-d"];
    tui.try_update_from(update).unwrap();
    desktop.try_update_from(update).unwrap();
    let expected = CliPaths(vec![
        CliPath::Folder("old-dir".into()),
        CliPath::Positional("new-pos".into()),
        CliPath::File("new-file".into()),
        CliPath::Positional("-d".into()),
    ]);
    assert_eq!(tui.common.paths, expected);
    assert_eq!(desktop.common.paths, expected);
}

#[test]
fn language_and_theme_ignore_letter_case() {
    let args = kubesmith(&["--lang", "ZH", "--theme", "Light"]).unwrap();
    assert_eq!(args.common.lang, Some(Language::Zh));
    assert_eq!(args.common.theme, Some(ThemeMode::Light));
}

#[test]
fn web_flag_alone_has_no_address_and_no_hosts() {
    let args = kubesmith(&["--web"]).unwrap();
    assert!(args.web);
    assert_eq!(args.listen, None);
    assert_eq!(args.mcp_listen, None);
}

#[test]
fn web_rejects_file_in_both_flag_orders() {
    for file in ["-f", "--file"] {
        for list in [["--web", file, "a.yaml"], [file, "a.yaml", "--web"]] {
            let error = usage_error(&list);
            assert_eq!(error.kind(), ErrorKind::ArgumentConflict, "{list:?}");
            assert_eq!(error.exit_code(), 2, "{list:?}");
            let message = error.to_string();
            assert!(message.contains("--web"), "{message}");
            assert!(message.contains("--file"), "{message}");
        }
    }
}

#[test]
fn web_accepts_dir_and_positional_paths() {
    let args = kubesmith(&["--web", "-d", "team", "a.yaml", "ops"]).unwrap();
    assert!(args.web);
    assert_eq!(
        args.common.paths,
        CliPaths(vec![
            CliPath::Folder("team".into()),
            CliPath::Positional("a.yaml".into()),
            CliPath::Positional("ops".into()),
        ])
    );
}

#[test]
fn both_applications_reject_the_removed_no_env_flag() {
    for error in [usage_error(&["--no-env"]), gui(&["--no-env"]).unwrap_err()] {
        assert_eq!(error.kind(), ErrorKind::UnknownArgument);
        assert_eq!(error.exit_code(), 2);
        assert!(error.to_string().contains("--no-env"), "{error}");
    }
}

#[test]
fn listen_sets_the_full_address() {
    for address in ["0.0.0.0:8820", "[::1]:9000"] {
        let expected: SocketAddr = address.parse().unwrap();
        assert_eq!(
            kubesmith(&["--web", "--listen", address]).unwrap().listen,
            Some(expected)
        );
    }
}

#[test]
fn mcp_capabilities_are_additive_and_accept_optional_address() {
    let stdio = kubesmith(&["--mcp"]).unwrap();
    assert!(stdio.mcp);
    assert_eq!(stdio.mcp_listen, None);

    let network = kubesmith(&["--mcp-listen"]).unwrap();
    assert!(!network.mcp);
    assert_eq!(network.mcp_listen, Some(McpListen::Default));

    let both = kubesmith(&[
        "--web",
        "--listen",
        "0.0.0.0:8820",
        "--mcp",
        "--mcp-listen",
        "0.0.0.0:8821",
    ])
    .unwrap();
    assert!(both.web);
    assert!(both.mcp);
    assert_eq!(both.listen, Some("0.0.0.0:8820".parse().unwrap()));
    assert_eq!(
        both.mcp_listen,
        Some(McpListen::Exact("0.0.0.0:8821".parse().unwrap()))
    );
}

#[test]
fn allowed_host_repeats_and_keeps_the_order() {
    let args = kubesmith(&[
        "--web",
        "--allowed-host",
        "kube.lan",
        "--allowed-host",
        "Proxy-1.Example.LAN",
    ])
    .unwrap();
    assert_eq!(args.allowed_hosts, ["kube.lan", "Proxy-1.Example.LAN"]);
}

#[test]
fn allowed_host_accepts_a_single_label_and_digits() {
    for name in ["kube", "host-2", "10.0.0.5"] {
        let args = kubesmith(&["--web", "--allowed-host", name]).unwrap();
        assert_eq!(args.allowed_hosts, [name], "name {name}");
    }
}

#[cfg(unix)]
#[test]
fn path_that_is_not_utf8_is_accepted() {
    use std::os::unix::ffi::OsStringExt;

    let name = OsString::from_vec(vec![b'f', 0xff]);
    let args = KubesmithArgs::try_parse_from([OsString::from("kubesmith"), name.clone()]).unwrap();
    assert_eq!(
        args.common.paths,
        CliPaths(vec![CliPath::Positional(name.into())])
    );
}

#[test]
fn usage_errors_have_exit_code_2() {
    let cases: [&[&str]; 15] = [
        &["--bogus"],
        &["--gui"],
        &["--tui"],
        &["--file"],
        &["--lang", "fr"],
        &["--theme", "blue"],
        &["--max-depth", "0"],
        &["--max-depth", "two"],
        &["--max-depth", "-1"],
        &["--ignore", "config["],
        &["--listen", "127.0.0.1:9000"],
        &["--mcp-listen", "127.0.0.1"],
        &["--allowed-host", "kube.lan"],
        &["--web", "--allowed-host", "-port"],
        &["--mcp-listen", "--allowed-host", "kube.lan"],
    ];
    for list in cases {
        let error = usage_error(list);
        assert_eq!(error.exit_code(), 2, "exit code for {list:?}");
        assert!(error.use_stderr(), "stderr for {list:?}");
    }
}

#[test]
fn usage_error_names_the_wrong_flag() {
    assert!(usage_error(&["--bogus"]).to_string().contains("--bogus"));
    assert!(
        usage_error(&["--mcp-listen", "127.0.0.1"])
            .to_string()
            .contains("--mcp-listen")
    );
    assert!(
        usage_error(&["--max-depth", "0"])
            .to_string()
            .contains("--max-depth")
    );
}

#[test]
fn unsupported_language_lists_the_five_codes() {
    let message = usage_error(&["--lang", "fr"]).to_string();
    assert!(message.contains("'fr'"), "{message}");
    assert!(message.contains("en, ru, es, de, zh"), "{message}");
}

#[test]
fn unknown_theme_lists_the_modes() {
    let message = usage_error(&["--theme", "blue"]).to_string();
    assert!(message.contains("'blue'"), "{message}");
    assert!(message.contains("system, light, dark"), "{message}");
}

#[test]
fn depth_of_1_is_accepted() {
    assert_eq!(
        kubesmith(&["--max-depth", "1"]).unwrap().common.max_depth,
        Some(1)
    );
}

#[test]
fn bad_depth_says_that_it_must_be_1_or_more() {
    for value in ["0", "two", "1.5", "+"] {
        let message = usage_error(&["--max-depth", value]).to_string();
        assert!(
            message.contains(&format!("'{value}' is not a whole number of 1 or more")),
            "message for {value}: {message}"
        );
    }
}

#[test]
fn invalid_ignore_pattern_names_the_pattern() {
    let message = usage_error(&["--ignore", "config["]).to_string();
    assert!(
        message.contains("'config[' is not a valid glob"),
        "{message}"
    );
}

#[test]
fn localized_value_errors_use_the_selected_language() {
    let cases = [
        (Language::En, "not a whole number", "not a valid glob"),
        (Language::Ru, "не является целым", "не является допустимым"),
        (
            Language::Es,
            "no es un número entero",
            "no es un glob válido",
        ),
        (Language::De, "keine ganze Zahl", "kein gültiger Glob"),
        (Language::Zh, "不是大于或等于 1 的整数", "不是有效的 glob"),
    ];
    for (language, depth_text, ignore_text) in cases {
        let depth = KubesmithArgs::try_parse_from_language(
            ["kubesmith", "--lang", language.code(), "--max-depth", "0"],
            language,
        )
        .unwrap_err()
        .to_string();
        assert!(depth.contains(depth_text), "{language:?}: {depth}");
        let ignore = KubesmithArgs::try_parse_from_language(
            [
                "kubesmith",
                "--lang",
                language.code(),
                "--ignore",
                "config[",
            ],
            language,
        )
        .unwrap_err()
        .to_string();
        assert!(ignore.contains(ignore_text), "{language:?}: {ignore}");
    }
}

#[test]
fn localized_help_keeps_source_and_fallback_details() {
    let help = kubesmith_command(Language::Ru).try_get_matches_from(["kubesmith", "--help"]);
    let message = help.unwrap_err().to_string();
    assert!(message.contains("KUBECONFIG"), "{message}");
    assert!(message.contains("--file"), "{message}");
    assert!(message.contains("web.password"), "{message}");
    assert!(message.contains("files.ignore"), "{message}");
    assert!(message.contains("Показать"), "{message}");
}

#[test]
fn bad_address_keeps_its_message() {
    for address in ["localhost:8820", "127.0.0.1", "8820", "127.0.0.1:99999"] {
        let message = usage_error(&["--web", "--listen", address]).to_string();
        assert!(
            message.contains(&format!(
                "'{address}' is not an address of the form IP:PORT"
            )),
            "message for {address}: {message}"
        );
    }
    for address in ["localhost:8821", "127.0.0.1", "8821", "127.0.0.1:99999"] {
        let message = usage_error(&["--mcp-listen", address]).to_string();
        assert!(
            message.contains(&format!(
                "'{address}' is not an address of the form IP:PORT"
            )),
            "message for {address}: {message}"
        );
    }
}

#[test]
fn bad_allowed_host_keeps_its_message() {
    for name in [
        "http://kube.lan",
        "kube.lan:8820",
        "kube.lan/",
        "[::1]",
        "kube_lan",
        "kube..lan",
        ".kube.lan",
        "kube.lan.",
        "*.kube.lan",
        "kube lan",
        "kube-",
        "kube.-lan",
        "",
        "-",
    ] {
        let error = usage_error(&["--web", "--allowed-host", name]);
        assert_eq!(error.exit_code(), 2, "exit code for '{name}'");
        let message = error.to_string();
        assert!(
            message.contains(&format!(
                "'{name}' is not a host name without port or scheme"
            )),
            "message for '{name}': {message}"
        );
    }
}

#[test]
fn gui_refuses_the_web_flags() {
    for list in [
        &["--web"][..],
        &["--listen", "127.0.0.1:9000"][..],
        &["--mcp"][..],
        &["--mcp-listen", "127.0.0.1:9000"][..],
        &["--allowed-host", "kube.lan"][..],
    ] {
        let error = gui(list).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnknownArgument, "{list:?}");
        assert_eq!(error.exit_code(), 2, "{list:?}");
    }
}

#[test]
fn help_of_kubesmith_lists_every_flag() {
    let help = usage_error(&["--help"]).to_string();
    for flag in [
        "-f, --file <FILE>",
        "-d, --dir <DIR>",
        "[PATH]...",
        "--recursive",
        "--max-depth <N>",
        "--ignore <GLOB>",
        "--read-only",
        "--lang <LANG>",
        "--theme <MODE>",
        "--config <FILE>",
        "-h, --help",
        "-V, --version",
        "--web",
        "--listen <ADDR:PORT>",
        "--allowed-host <NAME>",
        "--mcp",
        "--mcp-listen [<ADDR:PORT>]",
    ] {
        assert!(help.contains(flag), "flag {flag} in:\n{help}");
    }
    assert!(help.contains("Conflicts with --file"), "{help}");
    assert!(!help.contains("--no-env"), "{help}");
}

#[test]
fn help_of_the_gui_lists_the_common_flags_and_no_web_flag() {
    let help = gui(&["--help"]).unwrap_err().to_string();
    assert!(help.contains("--file <FILE>"), "{help}");
    assert!(help.contains("--config <FILE>"), "{help}");
    for flag in [
        "--web",
        "--listen",
        "--mcp",
        "--mcp-listen",
        "--allowed-host",
        "--no-env",
    ] {
        assert!(!help.contains(flag), "flag {flag} in:\n{help}");
    }
}

#[test]
fn version_of_the_gui_prints_its_name_and_the_build_version() {
    let error = gui(&["--version"]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::DisplayVersion);
    assert_eq!(error.exit_code(), 0);
    assert_eq!(
        error.to_string(),
        format!("kubesmith-gui {}\n", crate::VERSION)
    );
}

#[test]
fn localized_help_changes_descriptions_but_keeps_flags() {
    let error = kubesmith_command(Language::Ru)
        .try_get_matches_from(["kubesmith", "--help"])
        .unwrap_err();
    let help = error.to_string();
    assert!(help.contains("Редактирование kubeconfig"), "{help}");
    assert!(help.contains("--web"), "{help}");
    assert!(help.contains("Использование:"), "{help}");
}

#[test]
fn explicit_language_is_found_in_raw_arguments() {
    assert_eq!(
        language_from_args(["kubesmith", "--help", "--lang", "de"]),
        Language::De
    );
    assert_eq!(
        language_from_args(["kubesmith", "--lang=zh", "--version"]),
        Language::Zh
    );
    assert_eq!(language_from_args(["kubesmith", "--help"]), Language::En);
    assert_eq!(
        language_from_args(["kubesmith", "--lang", "fictional"]),
        Language::En
    );
}
