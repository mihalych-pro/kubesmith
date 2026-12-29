//! Rust types for the twelve v1 types of client-go `tools/clientcmd/api/v1`.
//!
//! Every field is optional, because a file can leave out any key. A list
//! keeps the order and the positions of the file, also for duplicate names.
//! A map keeps the order of the file. Secret fields use [`Secret`].

use std::fmt;

use crate::inspect::secrets;

/// A secret value, for example a token or a private key.
///
/// `Debug` shows no part of the value. There is no `Display`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Make a secret from `value`.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Return the secret value.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<masked>)")
    }
}

/// An untyped YAML value, as kubectl reads it. An extension holds one.
///
/// `Debug` shows only the length of strings and numbers, because the
/// content of an extension is unknown and can hold secrets.
#[derive(Clone, PartialEq, Eq)]
pub enum Value {
    /// A null value.
    Null,
    /// A boolean.
    Bool(bool),
    /// An integer or a float, as it is written.
    Number(String),
    /// A string.
    String(String),
    /// A sequence of values.
    Sequence(Vec<Value>),
    /// A mapping in the order of the file.
    Mapping(Vec<(String, Value)>),
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("Null"),
            Self::Bool(value) => write!(f, "Bool({value})"),
            Self::Number(text) => write!(f, "Number(<{} bytes>)", text.len()),
            Self::String(text) => write!(f, "String(<{} bytes>)", text.len()),
            Self::Sequence(items) => f.debug_tuple("Sequence").field(items).finish(),
            Self::Mapping(entries) => {
                let mut map = f.debug_map();
                for (key, value) in entries {
                    map.entry(&format_args!("<{} bytes>", key.len()), value);
                }
                map.finish()
            }
        }
    }
}

/// The root of a kubeconfig file (client-go `Config`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// `kind`.
    pub kind: Option<String>,
    /// `apiVersion`.
    pub api_version: Option<String>,
    /// `preferences`.
    pub preferences: Option<Preferences>,
    /// `clusters`.
    pub clusters: Option<Vec<NamedCluster>>,
    /// `users`.
    pub users: Option<Vec<NamedAuthInfo>>,
    /// `contexts`.
    pub contexts: Option<Vec<NamedContext>>,
    /// `current-context`.
    pub current_context: Option<String>,
    /// `extensions`.
    pub extensions: Option<Vec<NamedExtension>>,
}

/// `preferences` (client-go `Preferences`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preferences {
    /// `colors`.
    pub colors: Option<bool>,
    /// `extensions`.
    pub extensions: Option<Vec<NamedExtension>>,
}

/// An item of `clusters` (client-go `NamedCluster`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamedCluster {
    /// `name`.
    pub name: Option<String>,
    /// `cluster`.
    pub cluster: Option<Cluster>,
}

/// `cluster` of a cluster item (client-go `Cluster`).
///
/// `Debug` shows `<masked>` in place of the user info of `server` and
/// `proxy-url`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Cluster {
    /// `server`.
    pub server: Option<String>,
    /// `tls-server-name`.
    pub tls_server_name: Option<String>,
    /// `insecure-skip-tls-verify`.
    pub insecure_skip_tls_verify: Option<bool>,
    /// `certificate-authority`.
    pub certificate_authority: Option<String>,
    /// `certificate-authority-data`.
    pub certificate_authority_data: Option<String>,
    /// `proxy-url`.
    pub proxy_url: Option<String>,
    /// `disable-compression`.
    pub disable_compression: Option<bool>,
    /// `extensions`.
    pub extensions: Option<Vec<NamedExtension>>,
}

impl fmt::Debug for Cluster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cluster")
            .field("server", &self.server.as_deref().map(secrets::mask_server))
            .field("tls_server_name", &self.tls_server_name)
            .field("insecure_skip_tls_verify", &self.insecure_skip_tls_verify)
            .field("certificate_authority", &self.certificate_authority)
            .field(
                "certificate_authority_data",
                &self.certificate_authority_data,
            )
            .field(
                "proxy_url",
                &self.proxy_url.as_deref().map(secrets::mask_url),
            )
            .field("disable_compression", &self.disable_compression)
            .field("extensions", &self.extensions)
            .finish()
    }
}

/// An item of `users` (client-go `NamedAuthInfo`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamedAuthInfo {
    /// `name`.
    pub name: Option<String>,
    /// `user`.
    pub user: Option<AuthInfo>,
}

/// `user` of a user item (client-go `AuthInfo`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthInfo {
    /// `client-certificate`.
    pub client_certificate: Option<String>,
    /// `client-certificate-data`.
    pub client_certificate_data: Option<String>,
    /// `client-key`.
    pub client_key: Option<String>,
    /// `client-key-data`.
    pub client_key_data: Option<Secret>,
    /// `token`.
    pub token: Option<Secret>,
    /// `tokenFile`.
    pub token_file: Option<String>,
    /// `as`.
    pub impersonate: Option<String>,
    /// `as-uid`.
    pub impersonate_uid: Option<String>,
    /// `as-groups`.
    pub impersonate_groups: Option<Vec<String>>,
    /// `as-user-extra`.
    pub impersonate_user_extra: Option<Vec<(String, Vec<String>)>>,
    /// `username`.
    pub username: Option<String>,
    /// `password`.
    pub password: Option<Secret>,
    /// `auth-provider`.
    pub auth_provider: Option<AuthProviderConfig>,
    /// `exec`.
    pub exec: Option<ExecConfig>,
    /// `extensions`.
    pub extensions: Option<Vec<NamedExtension>>,
}

/// `auth-provider` (client-go `AuthProviderConfig`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthProviderConfig {
    /// `name`.
    pub name: Option<String>,
    /// `config`. Every value is a secret.
    pub config: Option<Vec<(String, Secret)>>,
}

/// `exec` (client-go `ExecConfig`).
///
/// `Debug` shows the argument count because row modes and patterns are set outside this type.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ExecConfig {
    /// `command`.
    pub command: Option<String>,
    /// `args`.
    pub args: Option<Vec<String>>,
    /// `env`.
    pub env: Option<Vec<ExecEnvVar>>,
    /// `apiVersion`.
    pub api_version: Option<String>,
    /// `installHint`.
    pub install_hint: Option<String>,
    /// `provideClusterInfo`.
    pub provide_cluster_info: Option<bool>,
    /// `interactiveMode`.
    pub interactive_mode: Option<String>,
}

impl fmt::Debug for ExecConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExecConfig")
            .field("command", &self.command)
            .field("args", &self.args.as_ref().map(Vec::len))
            .field("env", &self.env)
            .field("api_version", &self.api_version)
            .field("install_hint", &self.install_hint)
            .field("provide_cluster_info", &self.provide_cluster_info)
            .field("interactive_mode", &self.interactive_mode)
            .finish()
    }
}

/// An item of `env` of `exec` (client-go `ExecEnvVar`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecEnvVar {
    /// `name`.
    pub name: Option<String>,
    /// `value`.
    pub value: Option<Secret>,
}

/// An item of `contexts` (client-go `NamedContext`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamedContext {
    /// `name`.
    pub name: Option<String>,
    /// `context`.
    pub context: Option<Context>,
}

/// `context` of a context item (client-go `Context`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    /// `cluster`.
    pub cluster: Option<String>,
    /// `user`.
    pub user: Option<String>,
    /// `namespace`.
    pub namespace: Option<String>,
    /// `extensions`.
    pub extensions: Option<Vec<NamedExtension>>,
}

/// An item of an `extensions` list (client-go `NamedExtension`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamedExtension {
    /// `name`.
    pub name: Option<String>,
    /// `extension`. It can hold any value.
    pub extension: Option<Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_of_secret_hides_the_value() {
        let secret = Secret::new("fictional-MARKER");
        assert_eq!(format!("{secret:?}"), "Secret(<masked>)");
        assert_eq!(secret.expose(), "fictional-MARKER");
    }

    #[test]
    fn debug_of_value_hides_strings_numbers_and_keys() {
        let value = Value::Mapping(vec![
            (
                "key-MARKER".to_owned(),
                Value::String("text-MARKER".to_owned()),
            ),
            (
                "list".to_owned(),
                Value::Sequence(vec![
                    Value::Number("4242".to_owned()),
                    Value::Bool(true),
                    Value::Null,
                ]),
            ),
        ]);
        let output = format!("{value:?}");
        assert!(!output.contains("MARKER"), "{output}");
        assert!(!output.contains("4242"), "{output}");
        assert!(output.contains("Bool(true)"), "{output}");
    }

    #[test]
    fn debug_of_a_cluster_masks_the_user_info_of_urls() {
        let cluster = NamedCluster {
            name: Some("dev".to_owned()),
            cluster: Some(Cluster {
                server: Some("https://alice:server-MARKER@api.example.invalid:6443".to_owned()),
                proxy_url: Some("http://bob:marker@proxy.example.invalid:3128".to_owned()),
                tls_server_name: Some("api.example.invalid".to_owned()),
                ..Cluster::default()
            }),
        };
        let output = format!("{cluster:?}");
        for hidden in ["alice", "MARKER", "bob", "marker"] {
            assert!(!output.contains(hidden), "{hidden} in {output}");
        }
        assert!(
            output.contains(r#"server: Some("https://<masked>@api.example.invalid:6443")"#),
            "{output}"
        );
        assert!(
            output.contains(r#"proxy_url: Some("http://<masked>@proxy.example.invalid:3128")"#),
            "{output}"
        );
        assert!(output.contains("tls_server_name"), "{output}");
    }

    #[test]
    fn debug_of_a_cluster_masks_the_user_info_of_a_server_without_a_scheme() {
        let cluster = Cluster {
            server: Some("alice:fictional-pw@127.0.0.1:18089".to_owned()),
            proxy_url: Some("bob@proxy.example.invalid:3128".to_owned()),
            ..Cluster::default()
        };
        let output = format!("{cluster:?}");
        assert!(!output.contains("alice"), "{output}");
        assert!(!output.contains("fictional-pw"), "{output}");
        assert!(
            output.contains(r#"server: Some("<masked>@127.0.0.1:18089")"#),
            "{output}"
        );
        // client-go refuses a proxy URL without a scheme, so it is shown as it is.
        assert!(
            output.contains(r#"proxy_url: Some("bob@proxy.example.invalid:3128")"#),
            "{output}"
        );
    }

    #[test]
    fn debug_of_a_cluster_without_user_info_shows_the_urls() {
        let cluster = Cluster {
            server: Some("https://api.example.invalid/a@b".to_owned()),
            ..Cluster::default()
        };
        let output = format!("{cluster:?}");
        assert!(
            output.contains(r#"server: Some("https://api.example.invalid/a@b")"#),
            "{output}"
        );
        assert!(output.contains("proxy_url: None"), "{output}");
    }

    #[test]
    fn debug_of_exec_masks_secret_arguments() {
        let exec = ExecConfig {
            command: Some("kubectl".to_owned()),
            args: Some(
                [
                    "oidc-login",
                    "--oidc-client-secret=marker",
                    "--oidc-client-id=demo",
                    "--password",
                    "second-MARKER",
                ]
                .map(str::to_owned)
                .to_vec(),
            ),
            env: Some(vec![ExecEnvVar {
                name: Some("API_KEY".to_owned()),
                value: Some(Secret::new("env-MARKER")),
            }]),
            ..ExecConfig::default()
        };
        let output = format!("{exec:?}");
        assert!(!output.contains("marker"), "{output}");
        assert!(!output.contains("MARKER"), "{output}");
        assert!(output.contains("args: Some(5)"), "{output}");
        assert!(!output.contains("--oidc-client-id=demo"), "{output}");
        assert!(output.contains(r#"command: Some("kubectl")"#), "{output}");
    }
}
