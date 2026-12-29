//! Offline reads and atomic edit plans for one user.

mod detail;
mod edit;
mod rows;
pub(crate) use rows::secret_arguments;

#[cfg(test)]
mod tests;

pub use super::cluster_editor::{Change, Reason, Target, Value};
pub use detail::{Argument, Detail, Environment, Extra, Finding, ProviderValue, detail};
pub use edit::{Draft, Effect, Plan, plan};
pub use rows::{ArgumentEdit, EnvironmentEdit, ExtraEdit, GroupEdit, Mode, ProviderEdit};

use crate::inspect::secrets::SecretPatterns;
use crate::model::{Kubeconfig, NamedAuthInfo};
use crate::yaml::{NodeKind, YamlPath};
use std::fmt;

#[derive(Clone, Copy)]
pub struct Policy<'a> {
    /// An invalid argument matcher masks the entire list.
    pub argument_patterns: Option<&'a SecretPatterns>,
    /// A missing matcher masks every environment value.
    pub environment_secret: Option<&'a dyn Fn(&str) -> bool>,
    /// The caller verified the row bindings for the current subject.
    pub reviewed_modes: bool,
}

impl<'a> Policy<'a> {
    pub fn new(patterns: &'a SecretPatterns) -> Self {
        Self {
            argument_patterns: Some(patterns),
            environment_secret: None,
            reviewed_modes: false,
        }
    }

    fn environment_is_secret(self, name: &str) -> bool {
        self.environment_secret.is_none_or(|matches| matches(name))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    User,
    Name,
    Token,
    TokenFile,
    ClientCertificate,
    ClientCertificateData,
    ClientKey,
    ClientKeyData,
    Username,
    Password,
    Exec,
    ExecCommand,
    ExecApiVersion,
    ExecInteractiveMode,
    ExecInstallHint,
    ExecProvideClusterInfo,
    ExecArguments,
    ExecEnvironment,
    Provider,
    ProviderName,
    ProviderConfig,
    Impersonate,
    ImpersonateUid,
    ImpersonateGroups,
    ImpersonateExtra,
    Extensions,
}

impl Field {
    pub fn key(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Name => "name",
            Self::Token => "token",
            Self::TokenFile => "tokenFile",
            Self::ClientCertificate => "client-certificate",
            Self::ClientCertificateData => "client-certificate-data",
            Self::ClientKey => "client-key",
            Self::ClientKeyData => "client-key-data",
            Self::Username => "username",
            Self::Password => "password",
            Self::Exec => "exec",
            Self::ExecCommand => "command",
            Self::ExecApiVersion => "apiVersion",
            Self::ExecInteractiveMode => "interactiveMode",
            Self::ExecInstallHint => "installHint",
            Self::ExecProvideClusterInfo => "provideClusterInfo",
            Self::ExecArguments => "args",
            Self::ExecEnvironment => "env",
            Self::Provider => "auth-provider",
            Self::ProviderName => "name",
            Self::ProviderConfig => "config",
            Self::Impersonate => "as",
            Self::ImpersonateUid => "as-uid",
            Self::ImpersonateGroups => "as-groups",
            Self::ImpersonateExtra => "as-user-extra",
            Self::Extensions => "extensions",
        }
    }

    fn parent(self) -> Option<&'static str> {
        match self {
            Self::ExecCommand
            | Self::ExecApiVersion
            | Self::ExecInteractiveMode
            | Self::ExecInstallHint
            | Self::ExecProvideClusterInfo
            | Self::ExecArguments
            | Self::ExecEnvironment => Some("exec"),
            Self::ProviderName | Self::ProviderConfig => Some("auth-provider"),
            _ => None,
        }
    }

    fn relative(self) -> YamlPath {
        self.append_to(YamlPath::root())
    }

    fn append_to(self, parent: YamlPath) -> YamlPath {
        let parent = match self.parent() {
            Some(key) => parent.key(key),
            None => parent,
        };
        parent.key(self.key())
    }

    fn path(self, index: usize) -> YamlPath {
        let entry = item_path(index);
        match self {
            Self::Name | Self::User => entry.key(self.key()),
            _ => self.append_to(entry.key("user")),
        }
    }

    fn problem(self, reason: Reason) -> Problem {
        Problem {
            field: self,
            reason,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Problem {
    pub field: Field,
    pub reason: Reason,
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "user field {}: {:?}",
            self.field.key(),
            self.reason
        )
    }
}

impl std::error::Error for Problem {}

fn item_path(index: usize) -> YamlPath {
    YamlPath::root().key("users").index(index)
}

fn existing(model: &Kubeconfig, index: usize) -> Result<&NamedAuthInfo, Problem> {
    let unavailable = Field::User.problem(Reason::Unavailable);
    let item = model
        .view()
        .users
        .as_ref()
        .and_then(|items| items.get(index))
        .ok_or(unavailable)?;
    let document = model.document();
    let path = item_path(index);
    let user = path.clone().key("user");
    if document.node_kind(&path) != Some(NodeKind::Mapping)
        || document.is_alias_or_tagged(&user)
        || document.node_kind(&user).is_some_and(|kind| {
            kind != NodeKind::Mapping
                && !(kind == NodeKind::Scalar && document.scalar(&user).is_none())
        })
        || item.user.is_some() && document.node_kind(&user).is_none()
    {
        return Err(unavailable);
    }
    Ok(item)
}
