//! The fixtures of `tests/fixtures/validation`. kubectl v1.36.1 refuses each `invalid/` fixture
//! on load or on connect, and tries to connect with each `valid/` fixture (2026-12-09).

use super::*;
use crate::validation::Severity;

/// Return the name and the text of a fixture in `tests/fixtures/validation`.
macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../tests/fixtures/validation/", $name)),
        )
    };
}

/// The `invalid/` fixtures with the error code that each one gives.
const INVALID: [((&str, &str), Code); 30] = [
    (
        fixture!("invalid/api-version-v2.yaml"),
        Code::ApiVersionUnsupported,
    ),
    (
        fixture!("invalid/auth-provider-azure.yaml"),
        Code::AuthProviderRemoved,
    ),
    (
        fixture!("invalid/auth-provider-custom.yaml"),
        Code::AuthProviderUnknown,
    ),
    (
        fixture!("invalid/auth-provider-gcp.yaml"),
        Code::AuthProviderRemoved,
    ),
    (fixture!("invalid/base64-space.yaml"), Code::Base64Invalid),
    (
        fixture!("invalid/base64-unpadded.yaml"),
        Code::Base64Invalid,
    ),
    (fixture!("invalid/bool-list.yaml"), Code::TypeNotBool),
    (
        fixture!("invalid/ca-data-not-pem.yaml"),
        Code::CertificateUnreadable,
    ),
    (
        fixture!("invalid/certificate-without-key.yaml"),
        Code::UserKeyMissing,
    ),
    (
        fixture!("invalid/context-cluster-dangling.yaml"),
        Code::ContextClusterNotFound,
    ),
    (
        fixture!("invalid/current-context-dangling.yaml"),
        Code::CurrentContextNotFound,
    ),
    (
        fixture!("invalid/duplicate-extension.yaml"),
        Code::DuplicateName,
    ),
    (fixture!("invalid/duplicate-user.yaml"), Code::DuplicateName),
    (
        fixture!("invalid/encrypted-key.yaml"),
        Code::UserKeyUnreadable,
    ),
    (
        fixture!("invalid/exec-env-without-name.yaml"),
        Code::ExecEnvNameMissing,
    ),
    (
        fixture!("invalid/exec-mode-sometimes.yaml"),
        Code::ExecInteractiveModeInvalid,
    ),
    (
        fixture!("invalid/exec-v1-without-mode.yaml"),
        Code::ExecInteractiveModeMissing,
    ),
    (
        fixture!("invalid/exec-v1alpha1.yaml"),
        Code::ExecApiVersionUnsupported,
    ),
    (
        fixture!("invalid/exec-with-auth-provider.yaml"),
        Code::ExecWithAuthProvider,
    ),
    (
        fixture!("invalid/impersonation-without-user.yaml"),
        Code::UserImpersonationWithoutUser,
    ),
    (
        fixture!("invalid/insecure-with-ca-data.yaml"),
        Code::TlsInsecureWithCa,
    ),
    (
        fixture!("invalid/key-mismatch.yaml"),
        Code::UserCertKeyMismatch,
    ),
    (fixture!("invalid/kind-pod.yaml"), Code::KindUnsupported),
    (
        fixture!("invalid/oidc-without-issuer.yaml"),
        Code::AuthProviderConfigMissing,
    ),
    (
        fixture!("invalid/proxy-without-scheme.yaml"),
        Code::ClusterProxyUrlInvalid,
    ),
    (
        fixture!("invalid/server-empty.yaml"),
        Code::ClusterServerMissing,
    ),
    (
        fixture!("invalid/server-ftp.yaml"),
        Code::ClusterServerSchemeUnsupported,
    ),
    (
        fixture!("invalid/server-path-without-scheme.yaml"),
        Code::ClusterServerInvalid,
    ),
    (
        fixture!("invalid/server-port-letters.yaml"),
        Code::ClusterServerInvalid,
    ),
    (
        fixture!("invalid/token-and-basic.yaml"),
        Code::UserAuthMethodsConflict,
    ),
];

/// The `valid/` fixtures.
const VALID_FIXTURES: [(&str, &str); 8] = [
    fixture!("valid/ca-data.yaml"),
    fixture!("valid/client-certificate.yaml"),
    fixture!("valid/exec-v1beta1-without-mode.yaml"),
    fixture!("valid/insecure.yaml"),
    fixture!("valid/server-with-prefix.yaml"),
    fixture!("valid/server-without-scheme.yaml"),
    fixture!("valid/token.yaml"),
    fixture!("valid/unknown-key.yaml"),
];

#[test]
fn every_invalid_fixture_gives_its_error() {
    for ((name, text), code) in INVALID {
        let found = run(text);
        assert!(
            found
                .iter()
                .any(|diagnostic| diagnostic.code == code && diagnostic.severity == Severity::Error),
            "{name}: {found:#?}"
        );
    }
}

#[test]
fn no_valid_fixture_gives_an_error() {
    for (name, text) in VALID_FIXTURES {
        let errors: Vec<Diagnostic> = run(text)
            .into_iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .collect();
        assert_eq!(errors, [], "{name}");
    }
}
