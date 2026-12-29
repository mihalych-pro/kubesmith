//! The field-by-field read of an untyped [`Value`] into the typed view.
//!
//! A value of the wrong type gives a [`TypeProblem`] and the field stays
//! `None`. A key that the schema does not know gives an [`ExtraField`].
//! The read never stops early, so one bad field does not hide the others.
//!
//! A null value is an absent field, as in kubectl. A list keeps every
//! position: an item of the wrong type gives a problem and keeps its place
//! as an empty item, so positions in the view match positions in the file.

use super::types::{
    AuthInfo, AuthProviderConfig, Cluster, Config, Context, ExecConfig, ExecEnvVar, NamedAuthInfo,
    NamedCluster, NamedContext, NamedExtension, Preferences, Secret, Value,
};
use super::{Expected, ExtraField, TypeProblem};
use crate::yaml::YamlPath;

/// The result of a read: the view and what did not fit into it.
#[derive(Debug, Default)]
pub(super) struct Report {
    pub(super) extras: Vec<ExtraField>,
    pub(super) problems: Vec<TypeProblem>,
}

/// The entries of a mapping in the order of the file.
type Entries = [(String, Value)];

/// Read the root `value` into a [`Config`] and the found problems.
pub(super) fn read_config(value: &Value) -> (Config, Report) {
    let mut report = Report::default();
    let config = report
        .object(value, &YamlPath::root(), Report::config)
        .unwrap_or_default();
    (config, report)
}

impl Report {
    fn config(&mut self, entries: &Entries, path: &YamlPath) -> Config {
        let mut config = Config::default();
        for (key, value) in entries {
            let at = path.clone().key(key.as_str());
            match key.as_str() {
                "kind" => config.kind = self.string(value, at),
                "apiVersion" => config.api_version = self.string(value, at),
                "preferences" => config.preferences = self.object(value, &at, Self::preferences),
                "clusters" => config.clusters = self.list(value, &at, Self::named_cluster),
                "users" => config.users = self.list(value, &at, Self::named_auth_info),
                "contexts" => config.contexts = self.list(value, &at, Self::named_context),
                "current-context" => config.current_context = self.string(value, at),
                "extensions" => config.extensions = self.extensions(value, &at),
                _ => self.extra(at),
            }
        }
        config
    }

    fn preferences(&mut self, entries: &Entries, path: &YamlPath) -> Preferences {
        let mut preferences = Preferences::default();
        for (key, value) in entries {
            let at = path.clone().key(key.as_str());
            match key.as_str() {
                "colors" => preferences.colors = self.boolean(value, at),
                "extensions" => preferences.extensions = self.extensions(value, &at),
                _ => self.extra(at),
            }
        }
        preferences
    }

    fn named_cluster(&mut self, value: &Value, path: &YamlPath) -> Option<NamedCluster> {
        self.object(value, path, |report, entries, path| {
            let mut named = NamedCluster::default();
            for (key, value) in entries {
                let at = path.clone().key(key.as_str());
                match key.as_str() {
                    "name" => named.name = report.string(value, at),
                    "cluster" => named.cluster = report.object(value, &at, Self::cluster),
                    _ => report.extra(at),
                }
            }
            named
        })
    }

    fn cluster(&mut self, entries: &Entries, path: &YamlPath) -> Cluster {
        let mut cluster = Cluster::default();
        for (key, value) in entries {
            let at = path.clone().key(key.as_str());
            match key.as_str() {
                "server" => cluster.server = self.string(value, at),
                "tls-server-name" => cluster.tls_server_name = self.string(value, at),
                "insecure-skip-tls-verify" => {
                    cluster.insecure_skip_tls_verify = self.boolean(value, at);
                }
                "certificate-authority" => cluster.certificate_authority = self.string(value, at),
                "certificate-authority-data" => {
                    cluster.certificate_authority_data = self.string(value, at);
                }
                "proxy-url" => cluster.proxy_url = self.string(value, at),
                "disable-compression" => cluster.disable_compression = self.boolean(value, at),
                "extensions" => cluster.extensions = self.extensions(value, &at),
                _ => self.extra(at),
            }
        }
        cluster
    }

    fn named_auth_info(&mut self, value: &Value, path: &YamlPath) -> Option<NamedAuthInfo> {
        self.object(value, path, |report, entries, path| {
            let mut named = NamedAuthInfo::default();
            for (key, value) in entries {
                let at = path.clone().key(key.as_str());
                match key.as_str() {
                    "name" => named.name = report.string(value, at),
                    "user" => named.user = report.object(value, &at, Self::auth_info),
                    _ => report.extra(at),
                }
            }
            named
        })
    }

    fn auth_info(&mut self, entries: &Entries, path: &YamlPath) -> AuthInfo {
        let mut user = AuthInfo::default();
        for (key, value) in entries {
            let at = path.clone().key(key.as_str());
            match key.as_str() {
                "client-certificate" => user.client_certificate = self.string(value, at),
                "client-certificate-data" => user.client_certificate_data = self.string(value, at),
                "client-key" => user.client_key = self.string(value, at),
                "client-key-data" => user.client_key_data = self.secret(value, at),
                "token" => user.token = self.secret(value, at),
                "tokenFile" => user.token_file = self.string(value, at),
                "as" => user.impersonate = self.string(value, at),
                "as-uid" => user.impersonate_uid = self.string(value, at),
                "as-groups" => user.impersonate_groups = self.string_list(value, &at),
                "as-user-extra" => {
                    user.impersonate_user_extra = self.map(value, &at, |report, value, at| {
                        report.string_list(value, &at)
                    });
                }
                "username" => user.username = self.string(value, at),
                "password" => user.password = self.secret(value, at),
                "auth-provider" => {
                    user.auth_provider = self.object(value, &at, Self::auth_provider)
                }
                "exec" => user.exec = self.object(value, &at, Self::exec),
                "extensions" => user.extensions = self.extensions(value, &at),
                _ => self.extra(at),
            }
        }
        user
    }

    fn auth_provider(&mut self, entries: &Entries, path: &YamlPath) -> AuthProviderConfig {
        let mut provider = AuthProviderConfig::default();
        for (key, value) in entries {
            let at = path.clone().key(key.as_str());
            match key.as_str() {
                "name" => provider.name = self.string(value, at),
                "config" => {
                    provider.config =
                        self.map(value, &at, |report, value, at| report.secret(value, at));
                }
                _ => self.extra(at),
            }
        }
        provider
    }

    fn exec(&mut self, entries: &Entries, path: &YamlPath) -> ExecConfig {
        let mut exec = ExecConfig::default();
        for (key, value) in entries {
            let at = path.clone().key(key.as_str());
            match key.as_str() {
                "command" => exec.command = self.string(value, at),
                "args" => exec.args = self.string_list(value, &at),
                "env" => exec.env = self.list(value, &at, Self::exec_env_var),
                "apiVersion" => exec.api_version = self.string(value, at),
                "installHint" => exec.install_hint = self.string(value, at),
                "provideClusterInfo" => exec.provide_cluster_info = self.boolean(value, at),
                "interactiveMode" => exec.interactive_mode = self.string(value, at),
                _ => self.extra(at),
            }
        }
        exec
    }

    fn exec_env_var(&mut self, value: &Value, path: &YamlPath) -> Option<ExecEnvVar> {
        self.object(value, path, |report, entries, path| {
            let mut variable = ExecEnvVar::default();
            for (key, value) in entries {
                let at = path.clone().key(key.as_str());
                match key.as_str() {
                    "name" => variable.name = report.string(value, at),
                    "value" => variable.value = report.secret(value, at),
                    _ => report.extra(at),
                }
            }
            variable
        })
    }

    fn named_context(&mut self, value: &Value, path: &YamlPath) -> Option<NamedContext> {
        self.object(value, path, |report, entries, path| {
            let mut named = NamedContext::default();
            for (key, value) in entries {
                let at = path.clone().key(key.as_str());
                match key.as_str() {
                    "name" => named.name = report.string(value, at),
                    "context" => named.context = report.object(value, &at, Self::context),
                    _ => report.extra(at),
                }
            }
            named
        })
    }

    fn context(&mut self, entries: &Entries, path: &YamlPath) -> Context {
        let mut context = Context::default();
        for (key, value) in entries {
            let at = path.clone().key(key.as_str());
            match key.as_str() {
                "cluster" => context.cluster = self.string(value, at),
                "user" => context.user = self.string(value, at),
                "namespace" => context.namespace = self.string(value, at),
                "extensions" => context.extensions = self.extensions(value, &at),
                _ => self.extra(at),
            }
        }
        context
    }

    fn extensions(&mut self, value: &Value, path: &YamlPath) -> Option<Vec<NamedExtension>> {
        self.list(value, path, |report, value, path| {
            report.object(value, path, |report, entries, path| {
                let mut named = NamedExtension::default();
                for (key, value) in entries {
                    let at = path.clone().key(key.as_str());
                    match key.as_str() {
                        "name" => named.name = report.string(value, at),
                        // An extension can hold any value. A null value is no extension.
                        "extension" if *value != Value::Null => {
                            named.extension = Some(value.clone())
                        }
                        "extension" => {}
                        _ => report.extra(at),
                    }
                }
                named
            })
        })
    }

    /// Read a mapping with `read`. A null value gives `None`.
    fn object<T>(
        &mut self,
        value: &Value,
        path: &YamlPath,
        read: impl FnOnce(&mut Self, &Entries, &YamlPath) -> T,
    ) -> Option<T> {
        match value {
            Value::Null => None,
            Value::Mapping(entries) => Some(read(self, entries, path)),
            _ => self.wrong(path.clone(), Expected::Mapping),
        }
    }

    /// Read a sequence with `read` for each item. An item that gives `None`
    /// keeps its position as the default item.
    fn list<T: Default>(
        &mut self,
        value: &Value,
        path: &YamlPath,
        mut read: impl FnMut(&mut Self, &Value, &YamlPath) -> Option<T>,
    ) -> Option<Vec<T>> {
        match value {
            Value::Null => None,
            Value::Sequence(items) => Some(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        read(self, item, &path.clone().index(index)).unwrap_or_default()
                    })
                    .collect(),
            ),
            _ => self.wrong(path.clone(), Expected::Sequence),
        }
    }

    /// Read a mapping with any keys, with `read` for each value. A value that
    /// gives `None` keeps its key with the default value.
    fn map<T: Default>(
        &mut self,
        value: &Value,
        path: &YamlPath,
        mut read: impl FnMut(&mut Self, &Value, YamlPath) -> Option<T>,
    ) -> Option<Vec<(String, T)>> {
        self.object(value, path, |report, entries, path| {
            entries
                .iter()
                .map(|(key, value)| {
                    let item =
                        read(report, value, path.clone().key(key.as_str())).unwrap_or_default();
                    (key.clone(), item)
                })
                .collect()
        })
    }

    fn string_list(&mut self, value: &Value, path: &YamlPath) -> Option<Vec<String>> {
        self.list(value, path, |report, value, path| {
            report.string(value, path.clone())
        })
    }

    fn string(&mut self, value: &Value, path: YamlPath) -> Option<String> {
        match value {
            Value::Null => None,
            Value::String(text) => Some(text.clone()),
            _ => self.wrong(path, Expected::String),
        }
    }

    fn secret(&mut self, value: &Value, path: YamlPath) -> Option<Secret> {
        self.string(value, path).map(Secret::new)
    }

    fn boolean(&mut self, value: &Value, path: YamlPath) -> Option<bool> {
        match value {
            Value::Null => None,
            Value::Bool(flag) => Some(*flag),
            _ => self.wrong(path, Expected::Bool),
        }
    }

    fn extra(&mut self, path: YamlPath) {
        self.extras.push(ExtraField { path });
    }

    fn wrong<T>(&mut self, path: YamlPath, expected: Expected) -> Option<T> {
        self.problems.push(TypeProblem { path, expected });
        None
    }
}
