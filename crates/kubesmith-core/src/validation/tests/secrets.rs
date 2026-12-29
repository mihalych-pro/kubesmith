//! No diagnostic holds a secret, a server or proxy URL, or a file path.

use super::*;
use crate::i18n::Language;
use crate::validation::{FileChecks, message};

/// A document with `MARKER` in every secret field, in URLs and in file paths. Each of these
/// fields also has a problem, so validation reports a diagnostic for it.
const MARKED: &str = "\
clusters:
- name: dev
  cluster:
    server: ftp://alice:MARKER@MARKER.example.invalid/MARKER
    proxy-url: ftp://user:MARKER@proxy.example.invalid
    certificate-authority: MARKER/ca.crt
    certificate-authority-data: MARKER
    insecure-skip-tls-verify: true
- name: other
  cluster:
    server: MARKER.example.invalid:6443/MARKER
users:
- name: dev
  user:
    token: MARKER.MARKER.MARKER
    username: MARKER-user
    password: MARKER-password
    client-certificate: MARKER/client.crt
    client-certificate-data: MARKER
    client-key: MARKER/client.key
    client-key-data: MARKER
    tokenFile: MARKER/token
    as-groups: [MARKER-group]
    auth-provider:
      name: oidc
      config:
        client-secret: MARKER
    exec:
      command: MARKER/bin/plugin
      args: [--token=MARKER]
      apiVersion: client.authentication.k8s.io/v1
      env:
      - value: MARKER
contexts:
- name: dev
  context: {cluster: dev, user: dev}
";

#[test]
fn no_argument_message_or_debug_output_holds_a_marked_value() {
    let folder = tempfile::tempdir().unwrap();
    let options = Options {
        now: NOW,
        files: FileChecks::RelativeTo(folder.path().to_path_buf()),
    };
    let found = run_with(MARKED, &options);
    for code in [
        Code::ClusterServerSchemeUnsupported,
        Code::ClusterServerInvalid,
        Code::ClusterProxyUrlInvalid,
        Code::TlsInsecureWithCa,
        Code::Base64Invalid,
        Code::UserAuthMethodsConflict,
        Code::UserImpersonationWithoutUser,
        Code::ExecWithAuthProvider,
        Code::ExecEnvNameMissing,
        Code::AuthProviderConfigMissing,
        Code::FileUnreadable,
    ] {
        assert!(has(&found, code), "{code}: {found:#?}");
    }
    for diagnostic in &found {
        let debug = format!("{diagnostic:?}");
        assert!(!debug.contains("MARKER"), "{debug}");
        for (_, value) in &diagnostic.args {
            assert!(!value.contains("MARKER"), "{debug}");
        }
        for language in Language::ALL {
            let text = message(diagnostic, language);
            assert!(!text.contains("MARKER"), "{language}: {text}");
        }
    }
}
