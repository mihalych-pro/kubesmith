//! The server and proxy URL rules and the file checks through `validate`.

use super::*;
use crate::validation::FileChecks;

/// `VALID` with the server `server`.
fn with_server(server: &str) -> String {
    valid_with(
        "server: https://dev.example.invalid",
        &format!("server: '{server}'"),
    )
}

#[test]
fn host_and_port_without_scheme_is_valid() {
    assert_eq!(run(&with_server("dev.example.invalid:6443")), []);
}

#[test]
fn a_path_without_scheme_is_invalid() {
    let found = run(&with_server("dev.example.invalid:6443/prefix"));
    let diagnostic = only(&found, Code::ClusterServerInvalid);
    assert_eq!(diagnostic.path, path("clusters[0].cluster.server"));
    assert_eq!(diagnostic.args, [("cluster", "dev".to_owned())]);
    assert_eq!(found.len(), 1);
}

#[test]
fn a_port_that_is_not_a_number_is_invalid() {
    assert_eq!(
        codes(&run(&with_server("https://dev.example.invalid:abc"))),
        [Code::ClusterServerInvalid]
    );
}

#[test]
fn a_server_without_a_host_is_invalid() {
    for server in ["/", "#x", "?x", "@"] {
        assert_eq!(
            codes(&run(&with_server(server))),
            [Code::ClusterServerInvalid],
            "{server}"
        );
    }
}

#[test]
fn an_unsupported_scheme_names_the_scheme_only() {
    let found = run(&with_server("ftp://alice:fictional@dev.example.invalid"));
    let diagnostic = only(&found, Code::ClusterServerSchemeUnsupported);
    assert_eq!(diagnostic.path, path("clusters[0].cluster.server"));
    assert_eq!(
        diagnostic.args,
        [("cluster", "dev".to_owned()), ("scheme", "ftp".to_owned())]
    );
}

#[test]
fn a_proxy_without_scheme_is_invalid() {
    let text = valid_with(
        "    server: https://dev.example.invalid\n",
        "    server: https://dev.example.invalid\n    proxy-url: proxy.example.invalid:3128\n",
    );
    let found = run(&text);
    let diagnostic = only(&found, Code::ClusterProxyUrlInvalid);
    assert_eq!(diagnostic.path, path("clusters[0].cluster.proxy-url"));
    assert_eq!(diagnostic.args, [("cluster", "dev".to_owned())]);
}

#[test]
fn a_socks_proxy_and_an_empty_proxy_are_valid() {
    for proxy in ["socks5://127.0.0.1:1080", "\"\""] {
        let text = valid_with(
            "    server: https://dev.example.invalid\n",
            &format!("    server: https://dev.example.invalid\n    proxy-url: {proxy}\n"),
        );
        assert_eq!(run(&text), [], "{proxy}");
    }
}

/// A user with a certificate and a key file, a token file and an exec command with a path,
/// and a cluster with a CA file.
fn with_files(ca: &str, key: &str) -> String {
    format!(
        "clusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n    certificate-authority: {ca}\n\
         users:\n- name: dev\n  user:\n    client-certificate: dev.crt\n    client-key: {key}\n"
    )
}

#[test]
fn with_file_checks_off_a_missing_absolute_file_gives_nothing() {
    let text = with_files("/no/such/ca.crt", "/no/such/dev.key");
    assert!(!has(&run(&text), Code::FileUnreadable));
}

#[test]
fn with_file_checks_on_a_missing_relative_key_is_reported() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("ca.crt"), "fictional").unwrap();
    std::fs::write(folder.path().join("dev.crt"), "fictional").unwrap();
    let options = Options {
        now: NOW,
        files: FileChecks::RelativeTo(folder.path().to_path_buf()),
    };
    let text = with_files("ca.crt", "keys/dev.key");
    let found = run_with(&text, &options);
    let diagnostic = only(&found, Code::FileUnreadable);
    assert_eq!(diagnostic.path, path("users[0].user.client-key"));
    assert_eq!(diagnostic.severity, crate::validation::Severity::Warning);
    assert_eq!(diagnostic.args, [("field", "client-key".to_owned())]);

    std::fs::create_dir(folder.path().join("keys")).unwrap();
    std::fs::write(folder.path().join("keys/dev.key"), "fictional").unwrap();
    assert!(!has(&run_with(&text, &options), Code::FileUnreadable));
}

#[test]
fn file_checks_cover_ca_token_file_and_exec_command() {
    let folder = tempfile::tempdir().unwrap();
    let options = Options {
        now: NOW,
        files: FileChecks::RelativeTo(folder.path().to_path_buf()),
    };
    let command = format!("bin{}login", std::path::MAIN_SEPARATOR);
    let text = format!(
        "clusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n    certificate-authority: ca.crt\n\
         users:\n- name: dev\n  user:\n    tokenFile: token\n    exec:\n      command: '{command}'\n      \
         apiVersion: client.authentication.k8s.io/v1\n      interactiveMode: Never\n"
    );
    let paths: Vec<YamlPath> = run_with(&text, &options)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == Code::FileUnreadable)
        .map(|diagnostic| diagnostic.path)
        .collect();
    assert_eq!(
        paths,
        [
            path("clusters[0].cluster.certificate-authority"),
            path("users[0].user.tokenFile"),
            path("users[0].user.exec.command"),
        ]
    );
}
