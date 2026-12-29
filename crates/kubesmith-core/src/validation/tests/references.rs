//! The context rules: names, references and the namespace.

use super::*;

#[test]
fn a_context_with_an_unknown_cluster_is_an_error() {
    let found = run(&valid_with("    cluster: dev\n", "    cluster: prod\n"));
    let diagnostic = only(&found, Code::ContextClusterNotFound);
    assert_eq!(diagnostic.path, path("contexts[0].context.cluster"));
    assert_eq!(diagnostic.arg_value("context"), Some("dev"));
    assert_eq!(diagnostic.arg_value("cluster"), Some("prod"));
    assert_eq!(found.len(), 1);
}

#[test]
fn a_context_with_an_unknown_user_is_an_error() {
    let found = run(&valid_with("    user: dev\n", "    user: admin\n"));
    let diagnostic = only(&found, Code::ContextUserNotFound);
    assert_eq!(diagnostic.path, path("contexts[0].context.user"));
    assert_eq!(diagnostic.arg_value("user"), Some("admin"));
    assert_eq!(found.len(), 1);
}

#[test]
fn a_context_without_a_context_mapping_misses_cluster_and_user() {
    let found = run("contexts:\n- name: dev\n");
    assert_eq!(
        codes(&found),
        [Code::ContextUserMissing, Code::ContextClusterMissing]
    );
    assert_eq!(found[0].path, path("contexts[0].context.user"));
    assert_eq!(found[1].path, path("contexts[0].context.cluster"));
    assert_eq!(found[1].arg_value("context"), Some("dev"));
}

#[test]
fn empty_references_are_missing_not_unknown() {
    let found = run("contexts:\n- name: dev\n  context: {cluster: \"\", user: \"\"}\n");
    assert_eq!(
        codes(&found),
        [Code::ContextUserMissing, Code::ContextClusterMissing]
    );
}

#[test]
fn a_context_without_a_name_is_an_error() {
    let found =
        run(&valid_with("- name: dev\n  context:", "- context:")
            .replace("current-context: dev\n", ""));
    let diagnostic = only(&found, Code::ContextNameEmpty);
    assert_eq!(diagnostic.path, path("contexts[0].name"));
}

#[test]
fn a_named_context_has_no_name_error() {
    assert!(!has(&run(VALID), Code::ContextNameEmpty));
}

#[test]
fn an_upper_case_namespace_is_invalid() {
    let found = run(&valid_with(
        "    user: dev\n",
        "    user: dev\n    namespace: Team_A\n",
    ));
    let diagnostic = only(&found, Code::ContextNamespaceInvalid);
    assert_eq!(diagnostic.path, path("contexts[0].context.namespace"));
    assert_eq!(diagnostic.arg_value("namespace"), Some("Team_A"));
    assert_eq!(diagnostic.arg_value("context"), Some("dev"));
}

#[test]
fn a_dns_label_namespace_is_valid() {
    for namespace in ["team-a", "\"\"", "a0"] {
        let text = valid_with(
            "    user: dev\n",
            &format!("    user: dev\n    namespace: {namespace}\n"),
        );
        assert_eq!(run(&text), [], "{namespace}");
    }
}

#[test]
fn references_name_entries_of_the_right_list() {
    let text = "clusters:\n- name: a\n  cluster: {server: https://a.example.invalid}\n\
                users:\n- name: b\n\
                contexts:\n- name: c\n  context: {cluster: b, user: a}\n";
    assert_eq!(
        codes(&run(text)),
        [Code::ContextUserNotFound, Code::ContextClusterNotFound]
    );
}
