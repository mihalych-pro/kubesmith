//! Behavior tests of the kubeconfig model. All values are fictional.

use super::*;
use crate::yaml::{Scalar, SyntaxProblem};

/// A kubeconfig with every property of the schema. Each field in one object
/// has a different value. Secret values hold `MARKER`.
const EVERY_PROPERTY: &str = r#"# Fictional kubeconfig with every field.
apiVersion: v1
kind: Config
preferences:
  colors: true
  extensions:
  - name: pref-ext
    extension: {a: 1}
clusters:
- name: dev-cluster
  cluster:
    server: https://dev.example.invalid:6443
    tls-server-name: tls.example.invalid
    insecure-skip-tls-verify: false
    certificate-authority: /fictional/ca.crt
    certificate-authority-data: RklDVElPTkFMLUNB
    proxy-url: socks5://proxy.example.invalid:1080
    disable-compression: true
    extensions:
    - name: cluster-ext
      extension: [x]
users:
- name: dev-user
  user:
    client-certificate: /fictional/client.crt
    client-certificate-data: RklDVElPTkFMLUNFUlQ=
    client-key: /fictional/client.key
    client-key-data: key-data-MARKER
    token: token-MARKER
    tokenFile: /fictional/token
    as: admin
    as-uid: uid-1
    as-groups: [ops, dev]
    as-user-extra:
      scopes: [read, write]
    username: alice
    password: password-MARKER
    auth-provider:
      name: oidc
      config:
        id-token: oidc-MARKER
    exec:
      command: fictional-login
      args: [get-token, --fictional]
      env:
      - name: API_KEY
        value: env-MARKER
      apiVersion: client.authentication.k8s.io/v1
      installHint: install fictional-login
      provideClusterInfo: true
      interactiveMode: Never
    extensions:
    - name: user-ext
      extension: plain
contexts:
- name: dev-context
  context:
    cluster: dev-cluster
    user: dev-user
    namespace: team-a
    extensions:
    - name: context-ext
      extension: {b: 2}
current-context: dev-context
extensions:
- name: root-ext
  extension: {c: 3}
"#;

fn text(value: &str) -> Option<String> {
    Some(value.to_owned())
}

fn texts(values: &[&str]) -> Option<Vec<String>> {
    Some(values.iter().map(|value| (*value).to_owned()).collect())
}

fn secret(value: &str) -> Option<Secret> {
    Some(Secret::new(value))
}

fn extension(name: &str, value: Value) -> Option<Vec<NamedExtension>> {
    Some(vec![NamedExtension {
        name: text(name),
        extension: Some(value),
    }])
}

fn number_map(key: &str, number: &str) -> Value {
    Value::Mapping(vec![(key.to_owned(), Value::Number(number.to_owned()))])
}

/// The view that [`EVERY_PROPERTY`] gives.
fn every_property_view() -> Config {
    Config {
        kind: text("Config"),
        api_version: text("v1"),
        preferences: Some(Preferences {
            colors: Some(true),
            extensions: extension("pref-ext", number_map("a", "1")),
        }),
        clusters: Some(vec![NamedCluster {
            name: text("dev-cluster"),
            cluster: Some(Cluster {
                server: text("https://dev.example.invalid:6443"),
                tls_server_name: text("tls.example.invalid"),
                insecure_skip_tls_verify: Some(false),
                certificate_authority: text("/fictional/ca.crt"),
                certificate_authority_data: text("RklDVElPTkFMLUNB"),
                proxy_url: text("socks5://proxy.example.invalid:1080"),
                disable_compression: Some(true),
                extensions: extension(
                    "cluster-ext",
                    Value::Sequence(vec![Value::String("x".to_owned())]),
                ),
            }),
        }]),
        users: Some(vec![NamedAuthInfo {
            name: text("dev-user"),
            user: Some(AuthInfo {
                client_certificate: text("/fictional/client.crt"),
                client_certificate_data: text("RklDVElPTkFMLUNFUlQ="),
                client_key: text("/fictional/client.key"),
                client_key_data: secret("key-data-MARKER"),
                token: secret("token-MARKER"),
                token_file: text("/fictional/token"),
                impersonate: text("admin"),
                impersonate_uid: text("uid-1"),
                impersonate_groups: texts(&["ops", "dev"]),
                impersonate_user_extra: Some(vec![(
                    "scopes".to_owned(),
                    vec!["read".to_owned(), "write".to_owned()],
                )]),
                username: text("alice"),
                password: secret("password-MARKER"),
                auth_provider: Some(AuthProviderConfig {
                    name: text("oidc"),
                    config: Some(vec![("id-token".to_owned(), Secret::new("oidc-MARKER"))]),
                }),
                exec: Some(ExecConfig {
                    command: text("fictional-login"),
                    args: texts(&["get-token", "--fictional"]),
                    env: Some(vec![ExecEnvVar {
                        name: text("API_KEY"),
                        value: secret("env-MARKER"),
                    }]),
                    api_version: text("client.authentication.k8s.io/v1"),
                    install_hint: text("install fictional-login"),
                    provide_cluster_info: Some(true),
                    interactive_mode: text("Never"),
                }),
                extensions: extension("user-ext", Value::String("plain".to_owned())),
            }),
        }]),
        contexts: Some(vec![NamedContext {
            name: text("dev-context"),
            context: Some(Context {
                cluster: text("dev-cluster"),
                user: text("dev-user"),
                namespace: text("team-a"),
                extensions: extension("context-ext", number_map("b", "2")),
            }),
        }]),
        current_context: text("dev-context"),
        extensions: extension("root-ext", number_map("c", "3")),
    }
}

fn parse(text: &str) -> Kubeconfig {
    Kubeconfig::parse(text).expect("text parses")
}

fn path(segments: &str) -> YamlPath {
    // Build a path from `a.b.0.c`. A part of digits is an index.
    segments
        .split('.')
        .fold(YamlPath::root(), |path, part| match part.parse::<usize>() {
            Ok(index) => path.index(index),
            Err(_) => path.key(part),
        })
}

fn cluster(model: &Kubeconfig, index: usize) -> &Cluster {
    model.view().clusters.as_ref().expect("clusters")[index]
        .cluster
        .as_ref()
        .expect("cluster")
}

fn context(model: &Kubeconfig) -> &Context {
    model.view().contexts.as_ref().expect("contexts")[0]
        .context
        .as_ref()
        .expect("context")
}

fn cluster_with(field: &str) -> String {
    format!(
        "clusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n    {field}\n"
    )
}

fn context_with(field: &str) -> String {
    format!("contexts:\n- name: dev\n  context:\n    cluster: dev\n    {field}\n")
}

#[test]
fn unknown_key_in_a_cluster_is_an_extra_field_and_survives_an_edit() {
    let text = "clusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n    x-team: blue\n";
    let model = parse(text);
    assert_eq!(
        model.extras(),
        [ExtraField {
            path: path("clusters.0.cluster.x-team")
        }]
    );

    let mut document = model.document().clone();
    document
        .set_scalar(
            &path("clusters.0.cluster.server"),
            Scalar::String("https://prod.example.invalid".to_owned()),
        )
        .expect("edit applies");
    let edited = parse(&document.render());
    assert!(edited.document().render().contains("\n    x-team: blue\n"));
    assert_eq!(edited.extras(), model.extras());
    assert_eq!(
        cluster(&edited, 0).server.as_deref(),
        Some("https://prod.example.invalid")
    );
}

#[test]
fn unknown_keys_at_every_level_are_listed_with_their_paths() {
    let text = "\
x-root: 1
preferences: {x-pref: 1}
clusters:
- name: a
  x-item: 1
  cluster: {x-cluster: 1}
users:
- name: u
  user:
    x-user: 1
    auth-provider: {x-provider: 1}
    exec:
      x-exec: 1
      env: [{x-env: 1}]
contexts:
- {name: c, context: {x-context: 1}}
extensions:
- {name: e, x-ext: 1}
";
    let paths: Vec<YamlPath> = parse(text)
        .extras()
        .iter()
        .map(|extra| extra.path.clone())
        .collect();
    assert_eq!(
        paths,
        [
            path("x-root"),
            path("preferences.x-pref"),
            path("clusters.0.x-item"),
            path("clusters.0.cluster.x-cluster"),
            path("users.0.user.x-user"),
            path("users.0.user.auth-provider.x-provider"),
            path("users.0.user.exec.x-exec"),
            path("users.0.user.exec.env.0.x-env"),
            path("contexts.0.context.x-context"),
            path("extensions.0.x-ext"),
        ]
    );
}

#[test]
fn keys_are_case_sensitive_like_kubectl() {
    let model = parse(&cluster_with("Server: https://other.example.invalid"));
    assert_eq!(
        model.extras(),
        [ExtraField {
            path: path("clusters.0.cluster.Server")
        }]
    );
    assert_eq!(
        cluster(&model, 0).server.as_deref(),
        Some("https://dev.example.invalid")
    );
}

#[test]
fn list_in_a_boolean_field_is_a_type_problem_and_server_still_reads() {
    let model = parse(&cluster_with("insecure-skip-tls-verify: [true]"));
    assert_eq!(
        model.problems(),
        [TypeProblem {
            path: path("clusters.0.cluster.insecure-skip-tls-verify"),
            expected: Expected::Bool,
        }]
    );
    assert_eq!(cluster(&model, 0).insecure_skip_tls_verify, None);
    assert_eq!(
        cluster(&model, 0).server.as_deref(),
        Some("https://dev.example.invalid")
    );
}

#[test]
fn wrong_types_give_problems_with_the_expected_kind() {
    let text = "\
clusters: {}
users:
- name: u
  user: text
contexts:
- name: c
  context:
    namespace: [a]
current-context: {a: b}
";
    let model = parse(text);
    assert_eq!(
        model.problems(),
        [
            TypeProblem {
                path: path("clusters"),
                expected: Expected::Sequence
            },
            TypeProblem {
                path: path("users.0.user"),
                expected: Expected::Mapping
            },
            TypeProblem {
                path: path("contexts.0.context.namespace"),
                expected: Expected::String
            },
            TypeProblem {
                path: path("current-context"),
                expected: Expected::String
            },
        ]
    );
    assert_eq!(model.view().clusters, None);
    assert_eq!(
        model.view().users.as_ref().expect("users")[0]
            .name
            .as_deref(),
        Some("u")
    );
}

#[test]
fn yaml_1_1_words_in_a_boolean_field_read_like_kubectl() {
    for (word, expected) in [
        ("yes", true),
        ("Yes", true),
        ("YES", true),
        ("y", true),
        ("Y", true),
        ("on", true),
        ("On", true),
        ("ON", true),
        ("true", true),
        ("off", false),
        ("OFF", false),
        ("n", false),
        ("N", false),
        ("no", false),
        ("NO", false),
        ("False", false),
        ("!!bool yes", true),
    ] {
        let model = parse(&cluster_with(&format!("insecure-skip-tls-verify: {word}")));
        assert_eq!(model.problems(), [], "{word}");
        assert_eq!(
            cluster(&model, 0).insecure_skip_tls_verify,
            Some(expected),
            "{word}"
        );
    }
}

#[test]
fn values_that_kubectl_refuses_in_a_boolean_field_are_type_problems() {
    for word in ["yES", "oN", "'yes'", "\"true\"", "1", "0", "|-\n      true"] {
        let model = parse(&cluster_with(&format!("insecure-skip-tls-verify: {word}")));
        assert_eq!(
            model.problems(),
            [TypeProblem {
                path: path("clusters.0.cluster.insecure-skip-tls-verify"),
                expected: Expected::Bool,
            }],
            "{word}"
        );
    }
}

#[test]
fn plain_numbers_and_booleans_in_a_string_field_are_type_problems() {
    for value in [
        "0755", "017", "08", "0o17", "0x1F", "1_000", "1e3", ".inf", "12", "true", "yes", "on",
        "y", "Yes",
    ] {
        let model = parse(&context_with(&format!("namespace: {value}")));
        assert_eq!(
            model.problems(),
            [TypeProblem {
                path: path("contexts.0.context.namespace"),
                expected: Expected::String,
            }],
            "{value}"
        );
        assert_eq!(context(&model).namespace, None, "{value}");
    }
}

#[test]
fn values_that_kubectl_keeps_as_strings_read_as_strings() {
    for (value, expected) in [
        ("'0755'", "0755"),
        ("\"017\"", "017"),
        ("yES", "yES"),
        ("!!str yes", "yes"),
        ("2001-12-14", "2001-12-14"),
        ("190:20:30", "190:20:30"),
        ("0x", "0x"),
        ("1e999", "1e999"),
        ("''", ""),
        ("|-\n      yes", "yes"),
    ] {
        let model = parse(&context_with(&format!("namespace: {value}")));
        assert_eq!(model.problems(), [], "{value}");
        assert_eq!(
            context(&model).namespace.as_deref(),
            Some(expected),
            "{value}"
        );
    }
}

#[test]
fn null_reads_as_an_absent_field() {
    for value in ["", "~", "null", "NULL"] {
        let model = parse(&context_with(&format!("namespace: {value}")));
        assert_eq!(model.problems(), [], "{value:?}");
        assert_eq!(context(&model).namespace, None, "{value:?}");
    }
}

#[test]
fn null_items_and_map_values_read_as_empty_like_kubectl() {
    let text = "\
clusters:
- ~
- name: dev
users:
- name: u
  user:
    as-groups: [a, ~, b]
    auth-provider:
      config: {k: ~}
";
    let model = parse(text);
    assert_eq!(model.problems(), []);
    let clusters = model.view().clusters.as_ref().expect("clusters");
    assert_eq!(clusters[0], NamedCluster::default());
    assert_eq!(clusters[1].name.as_deref(), Some("dev"));
    let user = model.view().users.as_ref().expect("users")[0]
        .user
        .as_ref()
        .expect("user");
    assert_eq!(
        user.impersonate_groups,
        Some(vec!["a".to_owned(), String::new(), "b".to_owned()])
    );
    let config = user
        .auth_provider
        .as_ref()
        .and_then(|provider| provider.config.as_ref());
    assert_eq!(config, Some(&vec![("k".to_owned(), Secret::default())]));
}

#[test]
fn wrong_typed_list_item_keeps_its_position() {
    let model = parse("clusters:\n- just-text\n- name: dev\n");
    assert_eq!(
        model.problems(),
        [TypeProblem {
            path: path("clusters.0"),
            expected: Expected::Mapping
        }]
    );
    let clusters = model.view().clusters.as_ref().expect("clusters");
    assert_eq!(clusters.len(), 2);
    assert_eq!(clusters[0], NamedCluster::default());
    assert_eq!(clusters[1].name.as_deref(), Some("dev"));
}

#[test]
fn root_that_is_not_a_mapping_is_a_type_problem() {
    let model = parse("- a\n- b\n");
    assert_eq!(
        model.problems(),
        [TypeProblem {
            path: YamlPath::root(),
            expected: Expected::Mapping
        }]
    );
    assert_eq!(*model.view(), Config::default());
}

#[test]
fn empty_text_gives_an_empty_view() {
    let model = parse("");
    assert_eq!(*model.view(), Config::default());
    assert_eq!(model.extras(), []);
    assert_eq!(model.problems(), []);
}

#[test]
fn duplicate_names_are_kept_by_position() {
    let text = "\
clusters:
- name: dev
  cluster: {server: https://first.example.invalid}
- name: dev
  cluster: {server: https://second.example.invalid}
";
    let model = parse(text);
    assert_eq!(model.problems(), []);
    assert_eq!(
        cluster(&model, 0).server.as_deref(),
        Some("https://first.example.invalid")
    );
    assert_eq!(
        cluster(&model, 1).server.as_deref(),
        Some("https://second.example.invalid")
    );
}

#[test]
fn anchors_and_merge_keys_read_like_kubectl() {
    let text = "\
clusters:
- name: dev
  cluster: &base
    server: https://dev.example.invalid
    insecure-skip-tls-verify: yes
- name: prod
  cluster:
    <<: *base
    server: https://prod.example.invalid
";
    let model = parse(text);
    assert_eq!(model.problems(), []);
    assert_eq!(model.extras(), []);
    assert_eq!(
        cluster(&model, 1).server.as_deref(),
        Some("https://prod.example.invalid")
    );
    assert_eq!(cluster(&model, 1).insecure_skip_tls_verify, Some(true));
}

#[test]
fn invalid_yaml_that_the_lossless_parser_accepts_is_a_yaml_error() {
    for (text, line, column) in [
        ("current-context: a: b\n", 1, 19),
        ("a: b: c\n", 1, 5),
        ("current-context: \"dev\" text\n", 1, 24),
        ("current-context: 'dev' text\n", 1, 24),
    ] {
        assert!(
            YamlDocument::parse(text).is_ok(),
            "the lossless parser accepts {text:?}"
        );
        assert_eq!(
            Kubeconfig::parse(text).unwrap_err(),
            YamlError::Syntax {
                line,
                column,
                problem: SyntaxProblem::Other
            },
            "{text:?}"
        );
    }
}

#[test]
fn duplicate_key_is_a_yaml_error_without_the_key_or_value() {
    let text = "users:\n- name: u\n  user:\n    token: first-MARKER\n    token: second-MARKER\n";
    let error = Kubeconfig::parse(text).unwrap_err();
    assert_eq!(
        error,
        YamlError::Syntax {
            line: 5,
            column: 5,
            problem: SyntaxProblem::Other
        }
    );
    let message = format!("{error} {error:?}");
    assert!(
        !message.contains("MARKER") && !message.contains("token"),
        "{message}"
    );
}

#[test]
fn lossless_syntax_errors_keep_their_class() {
    let error = Kubeconfig::parse("current-context: 'dev\n").unwrap_err();
    assert!(matches!(
        error,
        YamlError::Syntax {
            problem: SyntaxProblem::UnterminatedString,
            ..
        }
    ));
}

#[test]
fn debug_of_the_model_shows_no_secret_value() {
    let model = parse(EVERY_PROPERTY);
    let output = format!("{model:?} {:#?}", model.view());
    assert!(!output.contains("MARKER"), "{output}");
    assert!(output.contains("dev-user"), "the view is in the output");
}

#[test]
fn debug_of_the_history_and_of_the_operation_types_shows_no_secret_value() {
    let mut history = History::new(parse(EVERY_PROPERTY), 10);
    history
        .apply(&Operation::RenameEntry {
            entry: EntryRef {
                kind: EntryKind::User,
                index: 0,
            },
            to: "renamed".to_owned(),
        })
        .expect("rename applies");
    let list = ListRef::ImpersonateUserExtra {
        user: 0,
        key: "scopes".to_owned(),
    };
    let values = [
        ItemValue::String("item-MARKER".to_owned()),
        ItemValue::EnvVar {
            name: "API_KEY".to_owned(),
            value: Secret::new("env-MARKER"),
        },
        ItemValue::Extension {
            name: "ext".to_owned(),
        },
    ];
    let output = format!(
        "{history:?} {history:#?} {list:?} {values:?} {:?} {:?}",
        RootField::PreferencesColors,
        ExtensionOwner::Root
    );
    assert!(!output.contains("MARKER"), "{output}");
}

#[test]
fn every_schema_property_reads_into_its_own_field() {
    let model = parse(EVERY_PROPERTY);
    assert_eq!(model.extras(), []);
    assert_eq!(model.problems(), []);
    assert_eq!(*model.view(), every_property_view());
}

#[test]
fn null_or_missing_extension_value_is_no_extension() {
    for item in [
        "{name: e, extension: ~}",
        "{name: e, extension: }",
        "{name: e}",
    ] {
        let model = parse(&format!("extensions:\n- {item}\n"));
        assert_eq!(model.problems(), [], "{item}");
        assert_eq!(
            model.view().extensions,
            Some(vec![NamedExtension {
                name: text("e"),
                extension: None
            }]),
            "{item}"
        );
    }
}

/// Two anchors for the merge tests: `a` with `server` and `tls-server-name`,
/// `b` with `server` and `proxy-url`.
const MERGE_ANCHORS: &str = "\
x-a: &a
  server: https://a.example.invalid
  tls-server-name: a.example.invalid
x-b: &b
  server: https://b.example.invalid
  proxy-url: http://b.example.invalid
clusters:
- name: dev
  cluster:
";

fn merged_cluster(body: &str) -> Cluster {
    let model = parse(&format!("{MERGE_ANCHORS}{body}"));
    assert_eq!(model.problems(), []);
    cluster(&model, 0).clone()
}

/// Each merge case was checked with kubectl v1.36.1 `config view` (2026-12-08).
#[test]
fn merge_key_after_an_explicit_key_overwrites_it_like_kubectl() {
    let cluster = merged_cluster("    server: https://explicit.example.invalid\n    <<: *a\n");
    assert_eq!(cluster.server, text("https://a.example.invalid"));
    assert_eq!(cluster.tls_server_name, text("a.example.invalid"));
}

#[test]
fn explicit_key_after_a_merge_key_wins_like_kubectl() {
    let cluster = merged_cluster("    <<: *a\n    server: https://explicit.example.invalid\n");
    assert_eq!(cluster.server, text("https://explicit.example.invalid"));
    assert_eq!(cluster.tls_server_name, text("a.example.invalid"));
}

#[test]
fn earlier_mapping_of_a_merge_list_wins_like_kubectl() {
    let cluster = merged_cluster("    <<: [*a, *b]\n");
    assert_eq!(cluster.server, text("https://a.example.invalid"));
    assert_eq!(cluster.tls_server_name, text("a.example.invalid"));
    assert_eq!(cluster.proxy_url, text("http://b.example.invalid"));

    let cluster = merged_cluster("    <<: [*a, {server: https://inline.example.invalid}]\n");
    assert_eq!(cluster.server, text("https://a.example.invalid"));
}

#[test]
fn later_merge_key_overwrites_an_earlier_one_like_kubectl() {
    let cluster = merged_cluster("    <<: *a\n    <<: *b\n");
    assert_eq!(cluster.server, text("https://b.example.invalid"));
    assert_eq!(cluster.tls_server_name, text("a.example.invalid"));
    assert_eq!(cluster.proxy_url, text("http://b.example.invalid"));
}

#[test]
fn tagged_merge_key_merges_and_quoted_one_is_an_unknown_key_like_kubectl() {
    let cluster = merged_cluster("    !!merge <<: *a\n");
    assert_eq!(cluster.server, text("https://a.example.invalid"));

    let model = parse(&format!("{MERGE_ANCHORS}    \"<<\": *a\n"));
    assert!(model.extras().contains(&ExtraField {
        path: path("clusters.0.cluster.<<")
    }));
    assert_eq!(cluster_or_default(&model).server, None);
}

fn cluster_or_default(model: &Kubeconfig) -> Cluster {
    model.view().clusters.as_ref().expect("clusters")[0]
        .cluster
        .clone()
        .unwrap_or_default()
}

#[test]
fn merge_of_a_scalar_is_a_yaml_error_like_kubectl() {
    let error = Kubeconfig::parse(&format!("{MERGE_ANCHORS}    <<: x\n")).unwrap_err();
    assert_eq!(
        error,
        YamlError::Syntax {
            line: 10,
            column: 9,
            problem: SyntaxProblem::Other
        }
    );
}

#[test]
fn tagged_values_in_fields_read_like_kubectl() {
    let model = parse(&context_with("namespace: !foo 0755"));
    assert_eq!(context(&model).namespace, text("0755"));

    let model = parse(&cluster_with("insecure-skip-tls-verify: !!bool \"yes\""));
    assert_eq!(cluster(&model, 0).insecure_skip_tls_verify, Some(true));

    let model = parse(&cluster_with("insecure-skip-tls-verify: !foo true"));
    assert_eq!(
        model.problems(),
        [TypeProblem {
            path: path("clusters.0.cluster.insecure-skip-tls-verify"),
            expected: Expected::Bool,
        }]
    );

    let model = parse(&context_with("namespace: !!int \"12\""));
    assert_eq!(
        model.problems(),
        [TypeProblem {
            path: path("contexts.0.context.namespace"),
            expected: Expected::String,
        }]
    );

    for value in ["!!bool tRUE", "!!bool \"yES\""] {
        let error = Kubeconfig::parse(&cluster_with(&format!("insecure-skip-tls-verify: {value}")));
        assert!(
            matches!(error, Err(YamlError::Syntax { line: 5, .. })),
            "{value}"
        );
    }
}

#[test]
fn many_users_that_share_one_exec_anchor_read() {
    let mut text = String::from("x-exec: &exec {command: fictional-login}\nusers:\n");
    for index in 0..120 {
        text.push_str(&format!("- name: u{index}\n  user:\n    exec: *exec\n"));
    }
    let model = parse(&text);
    let users = model.view().users.as_ref().expect("users");
    assert_eq!(users.len(), 120);
    assert!(users.iter().all(|named| {
        named
            .user
            .as_ref()
            .and_then(|user| user.exec.as_ref())
            .and_then(|exec| exec.command.as_deref())
            == Some("fictional-login")
    }));
}

#[test]
fn deeply_nested_extension_value_reads() {
    let depth = 62;
    let value = format!("{}x{}", "[".repeat(depth), "]".repeat(depth));
    let model = parse(&format!(
        "extensions:\n- name: deep\n  extension: {value}\n"
    ));
    assert_eq!(model.problems(), []);
    let mut found = model.view().extensions.as_ref().expect("extensions")[0]
        .extension
        .clone()
        .expect("extension");
    for _ in 0..depth {
        let Value::Sequence(mut items) = found else {
            panic!("a sequence at every level");
        };
        found = items.remove(0);
    }
    assert_eq!(found, Value::String("x".to_owned()));
}
