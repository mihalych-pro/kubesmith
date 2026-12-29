//! Structural diagnostics through `validate` and the document rules.

use super::*;
use crate::validation::Severity;

#[test]
fn a_list_in_a_boolean_field_is_type_not_bool() {
    let text = valid_with(
        "    server: https://dev.example.invalid\n",
        "    server: https://dev.example.invalid\n    insecure-skip-tls-verify: [true]\n",
    );
    let found = run(&text);
    let diagnostic = only(&found, Code::TypeNotBool);
    assert_eq!(
        diagnostic.path,
        path("clusters[0].cluster.insecure-skip-tls-verify")
    );
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(found.len(), 1, "{found:#?}");
}

#[test]
fn an_unknown_key_is_a_warning() {
    let text = valid_with(
        "    server: https://dev.example.invalid\n",
        "    server: https://dev.example.invalid\n    x-team: blue\n",
    );
    let found = run(&text);
    let diagnostic = only(&found, Code::UnknownField);
    assert_eq!(diagnostic.path, path("clusters[0].cluster.x-team"));
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert_eq!(found.len(), 1);
}

#[test]
fn a_field_with_a_type_problem_gets_no_second_diagnostic() {
    let text = "clusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n\
                users:\n- name: dev\n  user: {token: fictional-opaque-token}\n\
                contexts:\n- name: [dev]\n  context:\n    cluster: [dev]\n    user: dev\n\
                current-context: {a: b}\n";
    let found = run(text);
    assert_eq!(
        codes(&found),
        [
            Code::TypeNotString,
            Code::TypeNotString,
            Code::TypeNotString
        ]
    );
    assert_eq!(found[0].path, path("contexts[0].name"));
    assert_eq!(found[1].path, path("contexts[0].context.cluster"));
    assert_eq!(found[2].path, path("current-context"));
}

#[test]
fn an_entry_with_a_type_problem_gets_no_rule_for_its_missing_parts() {
    let found = run("contexts:\n- plain text\n- name: b\n  context: [x]\n");
    assert_eq!(
        codes(&found),
        [Code::TypeNotMapping, Code::TypeNotMapping],
        "{found:#?}"
    );
}

#[test]
fn a_kind_other_than_config_is_unsupported() {
    let found = run(&format!("kind: Pod\n{VALID}").replace("kind: Config\n", ""));
    let diagnostic = only(&found, Code::KindUnsupported);
    assert_eq!(diagnostic.path, path("kind"));
    assert_eq!(diagnostic.arg_value("value"), Some("Pod"));
    assert_eq!(found.len(), 1);
}

#[test]
fn kind_config_and_an_empty_kind_load() {
    assert_eq!(run(VALID), []);
    assert_eq!(run(&valid_with("kind: Config", "kind: \"\"")), []);
    assert!(has(
        &run(&valid_with("kind: Config", "kind: config")),
        Code::KindUnsupported
    ));
}

#[test]
fn an_api_version_other_than_v1_is_unsupported() {
    let found = run(&valid_with("apiVersion: v1", "apiVersion: v2"));
    let diagnostic = only(&found, Code::ApiVersionUnsupported);
    assert_eq!(diagnostic.path, path("apiVersion"));
    assert_eq!(diagnostic.arg_value("value"), Some("v2"));
    for refused in ["V1", "x/v1", "v1beta1"] {
        let text = valid_with("apiVersion: v1", &format!("apiVersion: {refused}"));
        assert!(has(&run(&text), Code::ApiVersionUnsupported), "{refused}");
    }
}

#[test]
fn api_versions_that_kubectl_loads_give_nothing() {
    for loaded in ["v1", "/v1", "\"\""] {
        let text = valid_with("apiVersion: v1", &format!("apiVersion: {loaded}"));
        assert_eq!(run(&text), [], "{loaded}");
    }
}

#[test]
fn missing_kind_and_version_give_nothing() {
    let text = VALID.replace("apiVersion: v1\nkind: Config\n", "");
    assert_eq!(run(&text), []);
}

#[test]
fn an_empty_document_gives_only_config_empty() {
    for text in [
        "",
        "{}\n",
        "clusters: []\nusers: []\ncurrent-context: \"\"\n",
    ] {
        let found = run(text);
        assert_eq!(codes(&found), [Code::ConfigEmpty], "{text:?}");
        assert_eq!(found[0].path, YamlPath::root());
        assert_eq!(found[0].severity, Severity::Info);
    }
}

#[test]
fn a_document_with_content_is_not_empty() {
    for text in [
        "current-context: dev\ncontexts: []\n",
        "extensions:\n- name: a\n  extension: {}\n",
        "preferences: {colors: true}\n",
        "users:\n- name: dev\n",
    ] {
        assert!(!has(&run(text), Code::ConfigEmpty), "{text}");
    }
}

#[test]
fn a_document_with_a_type_problem_is_not_empty() {
    assert_eq!(codes(&run("clusters: text\n")), [Code::TypeNotSequence]);
}

#[test]
fn preferences_are_deprecated() {
    let found = run("preferences: {colors: true}\n");
    let diagnostic = only(&found, Code::PreferencesDeprecated);
    assert_eq!(diagnostic.path, path("preferences"));
    assert_eq!(diagnostic.severity, Severity::Info);
    assert!(!has(&run(VALID), Code::PreferencesDeprecated));
}

#[test]
fn a_later_user_with_the_same_name_is_a_duplicate() {
    let text = "users:\n- name: admin\n- name: dev\n- name: admin\n";
    let found = run(text);
    let diagnostic = only(&found, Code::DuplicateName);
    assert_eq!(diagnostic.path, path("users[2].name"));
    assert_eq!(diagnostic.related, [path("users[0].name")]);
    assert_eq!(diagnostic.arg_value("name"), Some("admin"));
}

#[test]
fn every_later_duplicate_names_the_first_item() {
    let found = run("clusters:\n- name: a\n- name: a\n- name: a\n");
    let duplicates: Vec<_> = found
        .iter()
        .filter(|diagnostic| diagnostic.code == Code::DuplicateName)
        .map(|diagnostic| (diagnostic.path.clone(), diagnostic.related.clone()))
        .collect();
    assert_eq!(
        duplicates,
        [
            (path("clusters[1].name"), vec![path("clusters[0].name")]),
            (path("clusters[2].name"), vec![path("clusters[0].name")]),
        ]
    );
}

#[test]
fn missing_names_count_as_the_empty_name() {
    let found =
        run("contexts:\n- context: {cluster: a, user: a}\n- context: {cluster: a, user: a}\n");
    let diagnostic = only(&found, Code::DuplicateName);
    assert_eq!(diagnostic.path, path("contexts[1].name"));
    assert_eq!(diagnostic.arg_value("name"), Some(""));
}

#[test]
fn a_duplicate_extension_of_a_cluster_is_found() {
    let text = valid_with(
        "    server: https://dev.example.invalid\n",
        "    server: https://dev.example.invalid\n    extensions:\n    - name: meta\n      extension: {}\n    - name: meta\n      extension: {}\n",
    );
    let diagnostic = only(&run(&text), Code::DuplicateName);
    assert_eq!(
        diagnostic.path,
        path("clusters[0].cluster.extensions[1].name")
    );
    assert_eq!(
        diagnostic.related,
        [path("clusters[0].cluster.extensions[0].name")]
    );
}

#[test]
fn duplicate_extensions_of_every_list_are_found() {
    let extensions = "extensions:\n- name: x\n  extension: 1\n- name: x\n  extension: 2\n";
    let indented = |spaces: &str| extensions.replace('\n', &format!("\n{spaces}"));
    let text = format!(
        "{extensions}preferences:\n  {}\nusers:\n- name: u\n  user:\n    {}\ncontexts:\n- name: c\n  context:\n    {}\n",
        indented("  ").trim_end(),
        indented("    ").trim_end(),
        indented("    ").trim_end(),
    );
    let paths: Vec<YamlPath> = run(&text)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == Code::DuplicateName)
        .map(|diagnostic| diagnostic.path)
        .collect();
    assert_eq!(
        paths,
        [
            path("extensions[1].name"),
            path("preferences.extensions[1].name"),
            path("users[0].user.extensions[1].name"),
            path("contexts[0].context.extensions[1].name"),
        ]
    );
}

#[test]
fn distinct_names_give_no_duplicate() {
    assert!(!has(
        &run("users:\n- name: a\n- name: b\n"),
        Code::DuplicateName
    ));
}

#[test]
fn a_diagnostic_whose_related_field_has_a_type_problem_is_dropped() {
    let text = "clusters:\n- name: [a]\n  cluster: {server: https://a.example.invalid}\n\
                - cluster: {server: https://b.example.invalid}\n";
    assert_eq!(codes(&run(text)), [Code::TypeNotString]);
}

#[test]
fn a_dangling_current_context_is_an_error() {
    let found = run(&valid_with(
        "current-context: dev",
        "current-context: staging",
    ));
    let diagnostic = only(&found, Code::CurrentContextNotFound);
    assert_eq!(diagnostic.path, path("current-context"));
    assert_eq!(diagnostic.arg_value("context"), Some("staging"));
    assert_eq!(diagnostic.severity, Severity::Error);
}

#[test]
fn an_empty_current_context_names_nothing() {
    assert_eq!(
        run(&valid_with("current-context: dev", "current-context: \"\"")),
        []
    );
}

#[test]
fn rules_follow_the_documented_order() {
    let text = "x-a: 1\nkind: Pod\napiVersion: v2\npreferences: {}\n\
                users:\n- name: u\n- name: u\n\
                contexts:\n- name: c\n  context: {cluster: none, user: u, namespace: Bad_NS}\n\
                current-context: gone\n";
    assert_eq!(
        codes(&run(text)),
        [
            Code::UnknownField,
            Code::KindUnsupported,
            Code::ApiVersionUnsupported,
            Code::PreferencesDeprecated,
            Code::DuplicateName,
            Code::CurrentContextNotFound,
            Code::ContextClusterNotFound,
            Code::ContextNamespaceInvalid,
        ]
    );
}
