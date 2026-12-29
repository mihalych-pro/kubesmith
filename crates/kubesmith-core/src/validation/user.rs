//! The rules of one user (client-go `validation.go` `validateAuthInfo`, lines 264-347), of its
//! exec plugin and of its auth provider.

use super::data;
use super::document::extension_duplicates;
use super::files::{self, Check};
use super::{Code, Diagnostic, Options, is_set, name_of, set_fields};
use crate::model::{AuthInfo, AuthProviderConfig, ExecConfig, NamedAuthInfo, Secret};
use crate::yaml::YamlPath;

/// The exec `apiVersion` values that the exec plugin accepts (client-go
/// `plugin/pkg/client/auth/exec/exec.go` lines 76-78).
const EXEC_API_VERSIONS: [&str; 2] = [
    "client.authentication.k8s.io/v1",
    "client.authentication.k8s.io/v1beta1",
];

/// The exec `apiVersion` values for which client-go sets an empty `interactiveMode` to
/// `IfAvailable` (`api/v1/defaults.go` lines 27-37).
const INTERACTIVE_MODE_DEFAULTED: [&str; 2] = [
    "client.authentication.k8s.io/v1beta1",
    "client.authentication.k8s.io/v1alpha1",
];

/// The valid `interactiveMode` values (`validation.go` line 326).
const INTERACTIVE_MODES: [&str; 3] = ["Never", "IfAvailable", "Always"];

/// The auth providers that kubectl registers as stubs that report their removal
/// (`plugin/pkg/client/auth/gcp/gcp_stub.go` and `azure/azure_stub.go`, lines 26-36).
const REMOVED_PROVIDERS: [&str; 2] = ["gcp", "azure"];

/// The only auth provider that kubectl supports (`plugin/pkg/client/auth/plugins_providers.go`).
const OIDC: &str = "oidc";

/// The config keys that the `oidc` provider needs (`oidc/oidc.go` lines 111-120).
const OIDC_REQUIRED_KEYS: [&str; 2] = ["idp-issuer-url", "client-id"];

/// Return the diagnostics of the user `item` at `index`.
pub(super) fn diagnostics(
    index: usize,
    item: &NamedAuthInfo,
    options: &Options,
) -> Vec<Diagnostic> {
    let at = YamlPath::root().key("users").index(index).key("user");
    let name = name_of(&item.name);
    let default = AuthInfo::default();
    let user = item.user.as_ref().unwrap_or(&default);
    let mut found = extension_duplicates(&at.clone().key("extensions"), &user.extensions);
    found.extend(credentials(&at, name, user));
    if let Some(exec) = &user.exec {
        found.extend(exec_rules(&at, name, exec, user.auth_provider.is_some()));
    }
    if let Some(provider) = &user.auth_provider {
        found.extend(auth_provider(
            &at.clone().key("auth-provider"),
            name,
            provider,
        ));
    }
    found.extend(data::user(&at, name, user, options.now));
    found.extend(file_rules(&at, user, options));
    found
}

/// Return the rules of client certificates, keys, authentication methods and impersonation.
fn credentials(at: &YamlPath, name: &str, user: &AuthInfo) -> Vec<Diagnostic> {
    let field = |key: &str| at.clone().key(key);
    let with_user = |code: Code, path: YamlPath| Diagnostic::new(code, path).arg("user", name);
    let mut found = Vec::new();
    let cert_file = is_set(&user.client_certificate);
    let cert_data = is_set(&user.client_certificate_data);
    let key_file = is_set(&user.client_key);
    let key_data = is_secret_set(&user.client_key_data);
    if cert_file && cert_data {
        found.push(
            with_user(Code::UserCertFileAndData, field("client-certificate-data"))
                .related(field("client-certificate")),
        );
    }
    // client-go checks this pair only when a client certificate is set (lines 276-284). The
    // schema makes the two fields exclusive in every case, so this rule does too.
    if key_file && key_data {
        found.push(
            with_user(Code::UserKeyFileAndData, field("client-key-data"))
                .related(field("client-key")),
        );
    }
    if (cert_file || cert_data) && !key_file && !key_data {
        found.push(
            with_user(Code::UserKeyMissing, field("client-key-data")).related(field("client-key")),
        );
    }
    let methods = set_fields(
        at,
        &[
            ("username", is_set(&user.username)),
            ("password", is_secret_set(&user.password)),
        ],
    );
    if is_secret_set(&user.token) && !methods.is_empty() {
        found.push(with_user(Code::UserAuthMethodsConflict, field("token")).related_all(methods));
    }
    let requested = set_fields(
        at,
        &[
            ("as-uid", is_set(&user.impersonate_uid)),
            (
                "as-groups",
                user.impersonate_groups
                    .as_ref()
                    .is_some_and(|groups| !groups.is_empty()),
            ),
            (
                "as-user-extra",
                user.impersonate_user_extra
                    .as_ref()
                    .is_some_and(|extra| !extra.is_empty()),
            ),
        ],
    );
    if !requested.is_empty() && !is_set(&user.impersonate) {
        found.push(
            with_user(Code::UserImpersonationWithoutUser, field("as")).related_all(requested),
        );
    }
    found
}

/// Return the rules of the exec plugin (`validation.go` lines 308-330, `exec.go` line 174).
fn exec_rules(
    at: &YamlPath,
    name: &str,
    exec: &ExecConfig,
    has_auth_provider: bool,
) -> Vec<Diagnostic> {
    let exec_at = at.clone().key("exec");
    let field = |key: &str| exec_at.clone().key(key);
    let with_user = |code: Code, path: YamlPath| Diagnostic::new(code, path).arg("user", name);
    let mut found = Vec::new();
    if has_auth_provider {
        found.push(
            with_user(Code::ExecWithAuthProvider, exec_at.clone())
                .related(at.clone().key("auth-provider")),
        );
    }
    if !is_set(&exec.command) {
        found.push(with_user(Code::ExecCommandMissing, field("command")));
    }
    let api_version = name_of(&exec.api_version);
    if api_version.is_empty() {
        found.push(with_user(Code::ExecApiVersionMissing, field("apiVersion")));
    } else if !EXEC_API_VERSIONS.contains(&api_version) {
        found.push(
            with_user(Code::ExecApiVersionUnsupported, field("apiVersion"))
                .arg("value", api_version),
        );
    }
    for (index, variable) in exec.env.iter().flatten().enumerate() {
        if !is_set(&variable.name) {
            found.push(with_user(
                Code::ExecEnvNameMissing,
                field("env").index(index).key("name"),
            ));
        }
    }
    let mode = name_of(&exec.interactive_mode);
    if mode.is_empty() {
        if !INTERACTIVE_MODE_DEFAULTED.contains(&api_version) {
            found.push(with_user(
                Code::ExecInteractiveModeMissing,
                field("interactiveMode"),
            ));
        }
    } else if !INTERACTIVE_MODES.contains(&mode) {
        found.push(
            with_user(Code::ExecInteractiveModeInvalid, field("interactiveMode"))
                .arg("value", mode),
        );
    }
    found
}

/// Return the rules of the auth provider at `at` (`rest/plugin.go` line 79, the `gcp` and
/// `azure` stubs, `oidc/oidc.go` lines 111-120).
fn auth_provider(at: &YamlPath, name: &str, provider: &AuthProviderConfig) -> Vec<Diagnostic> {
    let provider_name = name_of(&provider.name);
    let name_path = at.clone().key("name");
    if REMOVED_PROVIDERS.contains(&provider_name) {
        return vec![
            Diagnostic::new(Code::AuthProviderRemoved, name_path)
                .arg("user", name)
                .arg("provider", provider_name),
        ];
    }
    if provider_name != OIDC {
        return vec![
            Diagnostic::new(Code::AuthProviderUnknown, name_path)
                .arg("user", name)
                .arg("provider", provider_name),
        ];
    }
    let config = provider.config.as_deref().unwrap_or_default();
    OIDC_REQUIRED_KEYS
        .into_iter()
        .filter(|key| {
            !config
                .iter()
                .any(|(name, value)| name == key && !value.expose().is_empty())
        })
        .map(|key| {
            Diagnostic::new(
                Code::AuthProviderConfigMissing,
                at.clone().key("config").key(key),
            )
            .arg("user", name)
            .arg("key", key)
        })
        .collect()
}

/// Return `file-unreadable` for each file of the user that cannot be used.
fn file_rules(at: &YamlPath, user: &AuthInfo, options: &Options) -> Vec<Diagnostic> {
    let checks = [
        ("client-certificate", user.client_certificate.as_deref()),
        ("client-key", user.client_key.as_deref()),
        ("tokenFile", user.token_file.as_deref()),
    ];
    let mut found: Vec<Diagnostic> = checks
        .into_iter()
        .filter_map(|(key, value)| files::unreadable(&options.files, at, key, value, Check::Opens))
        .collect();
    if let Some(exec) = &user.exec {
        let exec_at = at.clone().key("exec");
        found.extend(files::unreadable(
            &options.files,
            &exec_at,
            "command",
            exec.command.as_deref(),
            Check::CommandExists,
        ));
    }
    found
}

/// Return true when a secret is present and not empty.
fn is_secret_set(value: &Option<Secret>) -> bool {
    value
        .as_ref()
        .is_some_and(|secret| !secret.expose().is_empty())
}
