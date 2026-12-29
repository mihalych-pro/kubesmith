//! The user, exec and auth provider rules, and the exclusive groups of the schema.

use super::*;
use crate::schema;

/// A document with one user `dev` whose mapping holds `lines` (indented by four spaces).
fn user_with(lines: &str) -> String {
    format!("users:\n- name: dev\n  user:\n{lines}")
}

/// The codes of `user_with(lines)`.
fn user_codes(lines: &str) -> Vec<Code> {
    codes(&run(&user_with(lines)))
}

/// The lines of a valid exec plugin, followed by `extra`.
fn exec_with(extra: &str) -> String {
    format!(
        "    exec:\n      command: kubectl-login\n      apiVersion: client.authentication.k8s.io/v1\n      interactiveMode: Never\n{extra}"
    )
}

#[test]
fn certificate_file_and_data_together_are_an_error() {
    let found = run(&user_with(
        "    client-certificate: dev.crt\n    client-certificate-data: Zm9v\n    client-key: dev.key\n",
    ));
    let diagnostic = only(&found, Code::UserCertFileAndData);
    assert_eq!(
        diagnostic.path,
        path("users[0].user.client-certificate-data")
    );
    assert_eq!(
        diagnostic.related,
        [path("users[0].user.client-certificate")]
    );
    assert_eq!(diagnostic.arg_value("user"), Some("dev"));
}

#[test]
fn key_file_and_data_together_are_an_error() {
    let found = run(&user_with(
        "    client-certificate: dev.crt\n    client-key: dev.key\n    client-key-data: Zm9v\n",
    ));
    let diagnostic = only(&found, Code::UserKeyFileAndData);
    assert_eq!(diagnostic.path, path("users[0].user.client-key-data"));
    assert_eq!(diagnostic.related, [path("users[0].user.client-key")]);
}

#[test]
fn a_certificate_without_key_is_an_error_at_the_key_data() {
    let found = run(&user_with("    client-certificate-data: Zm9v\n"));
    let diagnostic = only(&found, Code::UserKeyMissing);
    assert_eq!(diagnostic.path, path("users[0].user.client-key-data"));
    assert_eq!(diagnostic.related, [path("users[0].user.client-key")]);
}

#[test]
fn a_certificate_with_a_key_file_has_its_key() {
    assert_eq!(
        user_codes("    client-certificate: dev.crt\n    client-key: dev.key\n"),
        []
    );
}

#[test]
fn a_token_with_basic_authentication_is_a_conflict_that_names_both_fields() {
    let found = run(&user_with(
        "    token: fictional-opaque-token\n    username: alice\n",
    ));
    let diagnostic = only(&found, Code::UserAuthMethodsConflict);
    assert_eq!(diagnostic.path, path("users[0].user.token"));
    assert_eq!(diagnostic.related, [path("users[0].user.username")]);
}

#[test]
fn a_token_with_username_and_password_names_both_others() {
    let found = run(&user_with(
        "    token: fictional-opaque-token\n    username: alice\n    password: fictional-password\n",
    ));
    assert_eq!(
        only(&found, Code::UserAuthMethodsConflict).related,
        [
            path("users[0].user.username"),
            path("users[0].user.password")
        ]
    );
}

#[test]
fn username_with_password_is_one_method() {
    assert_eq!(
        user_codes("    username: alice\n    password: fictional-password\n"),
        []
    );
}

#[test]
fn impersonation_details_without_a_user_are_an_error() {
    let found = run(&user_with(
        "    as-uid: \"1000\"\n    as-groups: [admins]\n    as-user-extra: {scopes: [view]}\n",
    ));
    let diagnostic = only(&found, Code::UserImpersonationWithoutUser);
    assert_eq!(diagnostic.path, path("users[0].user.as"));
    assert_eq!(
        diagnostic.related,
        [
            path("users[0].user.as-uid"),
            path("users[0].user.as-groups"),
            path("users[0].user.as-user-extra"),
        ]
    );
}

#[test]
fn impersonation_with_a_user_or_with_empty_details_is_valid() {
    assert_eq!(user_codes("    as: alice\n    as-groups: [admins]\n"), []);
    assert_eq!(user_codes("    as-groups: []\n    as-user-extra: {}\n"), []);
}

#[test]
fn exec_with_an_auth_provider_is_an_error() {
    let lines = exec_with(
        "    auth-provider:\n      name: oidc\n      config: {idp-issuer-url: https://issuer.example.invalid, client-id: kubesmith}\n",
    );
    let found = run(&user_with(&lines));
    let diagnostic = only(&found, Code::ExecWithAuthProvider);
    assert_eq!(diagnostic.path, path("users[0].user.exec"));
    assert_eq!(diagnostic.related, [path("users[0].user.auth-provider")]);
    assert_eq!(found.len(), 1);
}

#[test]
fn a_valid_exec_plugin_gives_nothing() {
    assert_eq!(user_codes(&exec_with("")), []);
}

#[test]
fn an_empty_exec_mapping_misses_command_version_and_mode() {
    let found = run(&user_with("    exec: {}\n"));
    assert_eq!(
        codes(&found),
        [
            Code::ExecCommandMissing,
            Code::ExecApiVersionMissing,
            Code::ExecInteractiveModeMissing,
        ]
    );
    assert_eq!(found[0].path, path("users[0].user.exec.command"));
    assert_eq!(found[1].path, path("users[0].user.exec.apiVersion"));
    assert_eq!(found[2].path, path("users[0].user.exec.interactiveMode"));
}

#[test]
fn a_removed_exec_version_is_unsupported() {
    let lines = exec_with("").replace("/v1\n", "/v1alpha1\n");
    let found = run(&user_with(&lines));
    let diagnostic = only(&found, Code::ExecApiVersionUnsupported);
    assert_eq!(
        diagnostic.arg_value("value"),
        Some("client.authentication.k8s.io/v1alpha1")
    );
    assert_eq!(found.len(), 1);
}

#[test]
fn both_supported_exec_versions_give_nothing() {
    for version in ["v1", "v1beta1"] {
        let lines = exec_with("").replace("/v1\n", &format!("/{version}\n"));
        assert_eq!(user_codes(&lines), [], "{version}");
    }
}

#[test]
fn an_env_item_without_a_name_is_an_error() {
    let lines = exec_with(
        "      env:\n      - name: TEAM\n        value: blue\n      - value: fictional\n",
    );
    let found = run(&user_with(&lines));
    let diagnostic = only(&found, Code::ExecEnvNameMissing);
    assert_eq!(diagnostic.path, path("users[0].user.exec.env[1].name"));
}

#[test]
fn version_v1_without_mode_misses_the_mode() {
    let lines = exec_with("").replace("      interactiveMode: Never\n", "");
    assert_eq!(user_codes(&lines), [Code::ExecInteractiveModeMissing]);
}

#[test]
fn versions_that_client_go_defaults_need_no_mode() {
    for version in ["v1beta1", "v1alpha1"] {
        let lines = exec_with("")
            .replace("      interactiveMode: Never\n", "")
            .replace("/v1\n", &format!("/{version}\n"));
        assert!(
            !user_codes(&lines).contains(&Code::ExecInteractiveModeMissing),
            "{version}"
        );
    }
}

#[test]
fn an_unknown_interactive_mode_is_invalid() {
    let lines = exec_with("").replace("Never", "Sometimes");
    let found = run(&user_with(&lines));
    let diagnostic = only(&found, Code::ExecInteractiveModeInvalid);
    assert_eq!(diagnostic.arg_value("value"), Some("Sometimes"));
    for mode in ["IfAvailable", "Always"] {
        assert_eq!(
            user_codes(&exec_with("").replace("Never", mode)),
            [],
            "{mode}"
        );
    }
}

#[test]
fn removed_auth_providers_are_errors() {
    for provider in ["gcp", "azure"] {
        let found = run(&user_with(&format!(
            "    auth-provider: {{name: {provider}}}\n"
        )));
        let diagnostic = only(&found, Code::AuthProviderRemoved);
        assert_eq!(diagnostic.path, path("users[0].user.auth-provider.name"));
        assert_eq!(diagnostic.arg_value("provider"), Some(provider));
        assert_eq!(found.len(), 1);
    }
}

#[test]
fn other_auth_providers_and_an_empty_name_are_unknown() {
    let found = run(&user_with("    auth-provider: {name: custom}\n"));
    assert_eq!(
        only(&found, Code::AuthProviderUnknown).arg_value("provider"),
        Some("custom")
    );
    let found = run(&user_with("    auth-provider: {config: {a: b}}\n"));
    assert_eq!(
        only(&found, Code::AuthProviderUnknown).arg_value("provider"),
        Some("")
    );
}

#[test]
fn oidc_without_issuer_misses_the_key() {
    let found = run(&user_with(
        "    auth-provider:\n      name: oidc\n      config: {client-id: kubesmith}\n",
    ));
    let diagnostic = only(&found, Code::AuthProviderConfigMissing);
    assert_eq!(
        diagnostic.path,
        path("users[0].user.auth-provider.config.idp-issuer-url")
    );
    assert_eq!(diagnostic.arg_value("key"), Some("idp-issuer-url"));
}

#[test]
fn oidc_without_config_misses_both_keys_and_empty_values_count_as_missing() {
    let found = run(&user_with("    auth-provider: {name: oidc}\n"));
    let keys: Vec<_> = found
        .iter()
        .filter_map(|diagnostic| diagnostic.arg_value("key"))
        .collect();
    assert_eq!(keys, ["idp-issuer-url", "client-id"]);
    let found = run(&user_with(
        "    auth-provider:\n      name: oidc\n      config: {idp-issuer-url: \"\", client-id: kubesmith}\n",
    ));
    assert!(has(&found, Code::AuthProviderConfigMissing));
}

#[test]
fn oidc_with_issuer_and_client_gives_nothing() {
    assert_eq!(
        user_codes(
            "    auth-provider:\n      name: oidc\n      config: {idp-issuer-url: https://issuer.example.invalid, client-id: kubesmith}\n"
        ),
        []
    );
}

/// A YAML value of the right type for a field of an exclusive group.
fn sample_value(field: &str) -> &'static str {
    match field {
        "certificate-authority" | "client-certificate" | "client-key" => "fictional/path.pem",
        "certificate-authority-data" | "client-certificate-data" | "client-key-data" => "Zm9v",
        "token" => "fictional-opaque-token",
        "username" => "alice",
        "password" => "fictional-password",
        "exec" => {
            "{command: kubectl-login, apiVersion: client.authentication.k8s.io/v1, interactiveMode: Never}"
        }
        "auth-provider" => {
            "{name: oidc, config: {idp-issuer-url: https://issuer.example.invalid, client-id: kubesmith}}"
        }
        other => panic!("the test has no sample value for {other}"),
    }
}

#[test]
fn every_exclusive_group_of_the_schema_gives_an_error_that_names_both_fields() {
    for (component, groups) in schema::exclusive_groups() {
        let (list, item_key) = match component.as_str() {
            "Cluster" => ("clusters", "cluster"),
            "AuthInfo" => ("users", "user"),
            other => panic!("the test has no document for the component {other}"),
        };
        for group in groups {
            let lines: String = group
                .iter()
                .map(|field| format!("    {field}: {}\n", sample_value(field)))
                .collect();
            let text = format!("{list}:\n- name: dev\n  {item_key}:\n{lines}");
            let expected: Vec<YamlPath> = group
                .iter()
                .map(|field| path(&format!("{list}[0].{item_key}")).key(field.as_str()))
                .collect();
            let found = run(&text);
            let names_all = found.iter().any(|diagnostic| {
                diagnostic.severity == crate::validation::Severity::Error
                    && expected.iter().all(|field| {
                        diagnostic.path == *field || diagnostic.related.contains(field)
                    })
            });
            assert!(names_all, "{component} {group:?}: {found:#?}");
        }
    }
}
