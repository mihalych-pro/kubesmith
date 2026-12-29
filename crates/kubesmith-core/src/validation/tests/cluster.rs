//! The cluster rules without URLs, certificate data and files.

use super::*;
use crate::validation::Severity;

/// `VALID` with `lines` added to the cluster mapping.
fn cluster_with(lines: &str) -> String {
    valid_with(
        "    server: https://dev.example.invalid\n",
        &format!("    server: https://dev.example.invalid\n{lines}"),
    )
}

#[test]
fn a_cluster_without_server_is_an_error_at_the_server_path() {
    let found = run(&valid_with(
        "    server: https://dev.example.invalid\n",
        "    tls-server-name: dev\n",
    ));
    let diagnostic = only(&found, Code::ClusterServerMissing);
    assert_eq!(diagnostic.path, path("clusters[0].cluster.server"));
    assert_eq!(diagnostic.arg_value("cluster"), Some("dev"));
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(found.len(), 1);
}

#[test]
fn an_empty_cluster_or_an_empty_server_misses_the_server() {
    for text in [
        "clusters:\n- name: dev\n",
        "clusters:\n- name: dev\n  cluster: {}\n",
        "clusters:\n- name: dev\n  cluster: {server: \"\"}\n",
    ] {
        assert_eq!(codes(&run(text)), [Code::ClusterServerMissing], "{text}");
    }
}

#[test]
fn a_server_with_a_type_problem_is_not_also_missing() {
    let found = run(&valid_with(
        "    server: https://dev.example.invalid\n",
        "    server: {host: dev}\n",
    ));
    assert_eq!(codes(&found), [Code::TypeNotString]);
    assert_eq!(found[0].path, path("clusters[0].cluster.server"));
}

#[test]
fn a_cluster_mapping_with_a_type_problem_gets_no_server_rule() {
    assert_eq!(
        codes(&run("clusters:\n- name: dev\n  cluster: text\n")),
        [Code::TypeNotMapping]
    );
}

#[test]
fn ca_file_and_data_together_are_an_error() {
    let found = run(&cluster_with(
        "    certificate-authority: ca.crt\n    certificate-authority-data: Zm9v\n",
    ));
    let diagnostic = only(&found, Code::ClusterCaFileAndData);
    assert_eq!(
        diagnostic.path,
        path("clusters[0].cluster.certificate-authority-data")
    );
    assert_eq!(
        diagnostic.related,
        [path("clusters[0].cluster.certificate-authority")]
    );
    assert_eq!(diagnostic.arg_value("cluster"), Some("dev"));
}

#[test]
fn one_ca_field_is_no_conflict() {
    assert!(!has(
        &run(&cluster_with("    certificate-authority: ca.crt\n")),
        Code::ClusterCaFileAndData
    ));
    assert!(!has(
        &run(&cluster_with(
            "    certificate-authority: ca.crt\n    certificate-authority-data: \"\"\n"
        )),
        Code::ClusterCaFileAndData
    ));
}

#[test]
fn skip_tls_with_ca_data_is_an_error_that_names_the_ca_field() {
    let found = run(&cluster_with(
        "    insecure-skip-tls-verify: true\n    certificate-authority-data: Zm9v\n",
    ));
    let diagnostic = only(&found, Code::TlsInsecureWithCa);
    assert_eq!(
        diagnostic.path,
        path("clusters[0].cluster.insecure-skip-tls-verify")
    );
    assert_eq!(
        diagnostic.related,
        [path("clusters[0].cluster.certificate-authority-data")]
    );
    assert_eq!(diagnostic.severity, Severity::Error);
    assert!(!has(&found, Code::TlsInsecure));
}

#[test]
fn skip_tls_with_both_ca_fields_names_both() {
    let found = run(&cluster_with(
        "    insecure-skip-tls-verify: true\n    certificate-authority-data: Zm9v\n    certificate-authority: ca.crt\n",
    ));
    assert_eq!(
        only(&found, Code::TlsInsecureWithCa).related,
        [
            path("clusters[0].cluster.certificate-authority"),
            path("clusters[0].cluster.certificate-authority-data"),
        ]
    );
}

#[test]
fn skip_tls_alone_is_a_warning() {
    let found = run(&cluster_with("    insecure-skip-tls-verify: true\n"));
    let diagnostic = only(&found, Code::TlsInsecure);
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert_eq!(diagnostic.arg_value("cluster"), Some("dev"));
    assert_eq!(found.len(), 1);
}

#[test]
fn tls_verification_on_gives_nothing() {
    assert_eq!(
        run(&cluster_with("    insecure-skip-tls-verify: false\n")),
        []
    );
    assert_eq!(
        run(&cluster_with("    insecure-skip-tls-verify: off\n")),
        []
    );
}
