//! The diagnostic codes and their severities.

use std::fmt;

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    /// kubectl refuses the file, refuses the entry, or silently uses another value.
    Error,
    /// kubectl works, but the result differs from the text, is unsafe, or depends on time.
    Warning,
    /// A note that needs no change.
    Info,
}

impl Severity {
    /// Return the lowercase name, for example `error`.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The stable code of a diagnostic. Its id is also the key of its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Code {
    /// `type-not-string`.
    TypeNotString,
    /// `type-not-bool`.
    TypeNotBool,
    /// `type-not-mapping`.
    TypeNotMapping,
    /// `type-not-sequence`.
    TypeNotSequence,
    /// `document-not-mapping`.
    DocumentNotMapping,
    /// `unknown-field`.
    UnknownField,
    /// `kind-unsupported`.
    KindUnsupported,
    /// `api-version-unsupported`.
    ApiVersionUnsupported,
    /// `config-empty`.
    ConfigEmpty,
    /// `preferences-deprecated`.
    PreferencesDeprecated,
    /// `duplicate-name`.
    DuplicateName,
    /// `current-context-not-found`.
    CurrentContextNotFound,
    /// `context-name-empty`.
    ContextNameEmpty,
    /// `context-user-missing`.
    ContextUserMissing,
    /// `context-user-not-found`.
    ContextUserNotFound,
    /// `context-cluster-missing`.
    ContextClusterMissing,
    /// `context-cluster-not-found`.
    ContextClusterNotFound,
    /// `context-namespace-invalid`.
    ContextNamespaceInvalid,
    /// `cluster-server-missing`.
    ClusterServerMissing,
    /// `cluster-server-invalid`.
    ClusterServerInvalid,
    /// `cluster-server-scheme-unsupported`.
    ClusterServerSchemeUnsupported,
    /// `cluster-proxy-url-invalid`.
    ClusterProxyUrlInvalid,
    /// `cluster-ca-file-and-data`.
    ClusterCaFileAndData,
    /// `tls-insecure-with-ca`.
    TlsInsecureWithCa,
    /// `tls-insecure`.
    TlsInsecure,
    /// `user-cert-file-and-data`.
    UserCertFileAndData,
    /// `user-key-file-and-data`.
    UserKeyFileAndData,
    /// `user-key-missing`.
    UserKeyMissing,
    /// `user-auth-methods-conflict`.
    UserAuthMethodsConflict,
    /// `user-impersonation-without-user`.
    UserImpersonationWithoutUser,
    /// `exec-with-auth-provider`.
    ExecWithAuthProvider,
    /// `exec-command-missing`.
    ExecCommandMissing,
    /// `exec-api-version-missing`.
    ExecApiVersionMissing,
    /// `exec-api-version-unsupported`.
    ExecApiVersionUnsupported,
    /// `exec-env-name-missing`.
    ExecEnvNameMissing,
    /// `exec-interactive-mode-missing`.
    ExecInteractiveModeMissing,
    /// `exec-interactive-mode-invalid`.
    ExecInteractiveModeInvalid,
    /// `auth-provider-removed`.
    AuthProviderRemoved,
    /// `auth-provider-unknown`.
    AuthProviderUnknown,
    /// `auth-provider-config-missing`.
    AuthProviderConfigMissing,
    /// `base64-invalid`.
    Base64Invalid,
    /// `certificate-unreadable`.
    CertificateUnreadable,
    /// `user-key-unreadable`.
    UserKeyUnreadable,
    /// `user-cert-key-mismatch`.
    UserCertKeyMismatch,
    /// `certificate-expired`.
    CertificateExpired,
    /// `certificate-not-yet-valid`.
    CertificateNotYetValid,
    /// `certificate-expires-soon`.
    CertificateExpiresSoon,
    /// `token-expired`.
    TokenExpired,
    /// `file-unreadable`.
    FileUnreadable,
}

impl Code {
    /// Every code, in the order of the rule table.
    pub const ALL: [Code; 49] = [
        Code::TypeNotString,
        Code::TypeNotBool,
        Code::TypeNotMapping,
        Code::TypeNotSequence,
        Code::DocumentNotMapping,
        Code::UnknownField,
        Code::KindUnsupported,
        Code::ApiVersionUnsupported,
        Code::ConfigEmpty,
        Code::PreferencesDeprecated,
        Code::DuplicateName,
        Code::CurrentContextNotFound,
        Code::ContextNameEmpty,
        Code::ContextUserMissing,
        Code::ContextUserNotFound,
        Code::ContextClusterMissing,
        Code::ContextClusterNotFound,
        Code::ContextNamespaceInvalid,
        Code::ClusterServerMissing,
        Code::ClusterServerInvalid,
        Code::ClusterServerSchemeUnsupported,
        Code::ClusterProxyUrlInvalid,
        Code::ClusterCaFileAndData,
        Code::TlsInsecureWithCa,
        Code::TlsInsecure,
        Code::UserCertFileAndData,
        Code::UserKeyFileAndData,
        Code::UserKeyMissing,
        Code::UserAuthMethodsConflict,
        Code::UserImpersonationWithoutUser,
        Code::ExecWithAuthProvider,
        Code::ExecCommandMissing,
        Code::ExecApiVersionMissing,
        Code::ExecApiVersionUnsupported,
        Code::ExecEnvNameMissing,
        Code::ExecInteractiveModeMissing,
        Code::ExecInteractiveModeInvalid,
        Code::AuthProviderRemoved,
        Code::AuthProviderUnknown,
        Code::AuthProviderConfigMissing,
        Code::Base64Invalid,
        Code::CertificateUnreadable,
        Code::UserKeyUnreadable,
        Code::UserCertKeyMismatch,
        Code::CertificateExpired,
        Code::CertificateNotYetValid,
        Code::CertificateExpiresSoon,
        Code::TokenExpired,
        Code::FileUnreadable,
    ];

    /// Return the kebab-case id, for example `duplicate-name`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Code::TypeNotString => "type-not-string",
            Code::TypeNotBool => "type-not-bool",
            Code::TypeNotMapping => "type-not-mapping",
            Code::TypeNotSequence => "type-not-sequence",
            Code::DocumentNotMapping => "document-not-mapping",
            Code::UnknownField => "unknown-field",
            Code::KindUnsupported => "kind-unsupported",
            Code::ApiVersionUnsupported => "api-version-unsupported",
            Code::ConfigEmpty => "config-empty",
            Code::PreferencesDeprecated => "preferences-deprecated",
            Code::DuplicateName => "duplicate-name",
            Code::CurrentContextNotFound => "current-context-not-found",
            Code::ContextNameEmpty => "context-name-empty",
            Code::ContextUserMissing => "context-user-missing",
            Code::ContextUserNotFound => "context-user-not-found",
            Code::ContextClusterMissing => "context-cluster-missing",
            Code::ContextClusterNotFound => "context-cluster-not-found",
            Code::ContextNamespaceInvalid => "context-namespace-invalid",
            Code::ClusterServerMissing => "cluster-server-missing",
            Code::ClusterServerInvalid => "cluster-server-invalid",
            Code::ClusterServerSchemeUnsupported => "cluster-server-scheme-unsupported",
            Code::ClusterProxyUrlInvalid => "cluster-proxy-url-invalid",
            Code::ClusterCaFileAndData => "cluster-ca-file-and-data",
            Code::TlsInsecureWithCa => "tls-insecure-with-ca",
            Code::TlsInsecure => "tls-insecure",
            Code::UserCertFileAndData => "user-cert-file-and-data",
            Code::UserKeyFileAndData => "user-key-file-and-data",
            Code::UserKeyMissing => "user-key-missing",
            Code::UserAuthMethodsConflict => "user-auth-methods-conflict",
            Code::UserImpersonationWithoutUser => "user-impersonation-without-user",
            Code::ExecWithAuthProvider => "exec-with-auth-provider",
            Code::ExecCommandMissing => "exec-command-missing",
            Code::ExecApiVersionMissing => "exec-api-version-missing",
            Code::ExecApiVersionUnsupported => "exec-api-version-unsupported",
            Code::ExecEnvNameMissing => "exec-env-name-missing",
            Code::ExecInteractiveModeMissing => "exec-interactive-mode-missing",
            Code::ExecInteractiveModeInvalid => "exec-interactive-mode-invalid",
            Code::AuthProviderRemoved => "auth-provider-removed",
            Code::AuthProviderUnknown => "auth-provider-unknown",
            Code::AuthProviderConfigMissing => "auth-provider-config-missing",
            Code::Base64Invalid => "base64-invalid",
            Code::CertificateUnreadable => "certificate-unreadable",
            Code::UserKeyUnreadable => "user-key-unreadable",
            Code::UserCertKeyMismatch => "user-cert-key-mismatch",
            Code::CertificateExpired => "certificate-expired",
            Code::CertificateNotYetValid => "certificate-not-yet-valid",
            Code::CertificateExpiresSoon => "certificate-expires-soon",
            Code::TokenExpired => "token-expired",
            Code::FileUnreadable => "file-unreadable",
        }
    }

    /// Return the severity that every diagnostic with this code has.
    pub const fn severity(self) -> Severity {
        match self {
            Code::UnknownField
            | Code::TlsInsecure
            | Code::CertificateExpired
            | Code::CertificateNotYetValid
            | Code::TokenExpired
            | Code::FileUnreadable => Severity::Warning,
            Code::ConfigEmpty | Code::PreferencesDeprecated | Code::CertificateExpiresSoon => {
                Severity::Info
            }
            _ => Severity::Error,
        }
    }
}

/// The ids of every code, in the order of `Code::ALL`. They are the keys of the message area.
pub(crate) const MESSAGE_KEYS: [&str; Code::ALL.len()] = {
    let mut keys = [""; Code::ALL.len()];
    let mut index = 0;
    while index < keys.len() {
        keys[index] = Code::ALL[index].as_str();
        index += 1;
    }
    keys
};

impl fmt::Display for Code {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severities_follow_the_rule_table() {
        assert_eq!(Code::TlsInsecureWithCa.severity(), Severity::Error);
        assert_eq!(Code::TlsInsecure.severity(), Severity::Warning);
        assert_eq!(Code::UnknownField.severity(), Severity::Warning);
        assert_eq!(Code::CertificateExpired.severity(), Severity::Warning);
        assert_eq!(Code::CertificateExpiresSoon.severity(), Severity::Info);
        assert_eq!(Code::ConfigEmpty.severity(), Severity::Info);
        assert_eq!(Code::UserCertKeyMismatch.severity(), Severity::Error);
    }

    #[test]
    fn display_writes_the_id() {
        assert_eq!(Code::DuplicateName.to_string(), "duplicate-name");
        assert_eq!(Severity::Warning.to_string(), "warning");
    }
}
