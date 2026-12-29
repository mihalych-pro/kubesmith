//! The certificate, key and token rules with the fictional fixtures of the inspectors.

use ::base64::Engine as _;
use ::base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

use super::*;
use crate::validation::Severity;

/// Return the bytes of a file in `tests/fixtures/inspect`.
macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("../../../tests/fixtures/inspect/", $name)).as_slice()
    };
}

/// 2026-01-01T00:00:00Z: the start of `client-rsa.pem` and `ca.pem`.
const CLIENT_START: i64 = 1_767_225_600;
/// 2031-01-01T00:00:00Z: the end of `client-rsa.pem`.
const CLIENT_END: i64 = 1_924_992_000;
/// 2036-01-01T00:00:00Z: the end of `ca.pem`.
const CA_END: i64 = 2_082_758_400;
const DAY: i64 = 86_400;

fn data(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// A cluster `dev` with the CA data `ca`, quoted with double quotes.
fn cluster_with_ca(ca: &str) -> String {
    format!(
        "clusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n    certificate-authority-data: \"{ca}\"\n"
    )
}

/// A user `dev` with `lines` (indented by four spaces).
fn user_with(lines: &str) -> String {
    format!("users:\n- name: dev\n  user:\n{lines}")
}

/// A user `dev` with client certificate and key data.
fn pair(certificate: &[u8], key: &[u8]) -> String {
    user_with(&format!(
        "    client-certificate-data: {}\n    client-key-data: {}\n",
        data(certificate),
        data(key)
    ))
}

fn at(now: i64, text: &str) -> Vec<Diagnostic> {
    run_with(text, &Options::new(UnixTime(now)))
}

#[test]
fn base64_cases_match_kubectl() {
    let found = run(&cluster_with_ca("YWJjZA"));
    let diagnostic = only(&found, Code::Base64Invalid);
    assert_eq!(
        diagnostic.path,
        path("clusters[0].cluster.certificate-authority-data")
    );
    assert_eq!(
        diagnostic.args,
        [("field", "certificate-authority-data".to_owned())]
    );
    assert!(!has(&found, Code::CertificateUnreadable));
    assert!(has(&run(&cluster_with_ca("YW Jj")), Code::Base64Invalid));
    for loaded in ["YWJ=", "YW\\r\\nJj", "YW\\nJj"] {
        let found = run(&cluster_with_ca(loaded));
        assert!(!has(&found, Code::Base64Invalid), "{loaded}");
        assert!(has(&found, Code::CertificateUnreadable), "{loaded}");
    }
}

#[test]
fn base64_that_holds_no_certificate_is_unreadable() {
    let found = run(&cluster_with_ca("YWJj"));
    let diagnostic = only(&found, Code::CertificateUnreadable);
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(
        diagnostic.arg_value("field"),
        Some("certificate-authority-data")
    );
    assert!(!has(&found, Code::Base64Invalid));
}

#[test]
fn a_der_certificate_is_unreadable_because_kubectl_needs_pem() {
    let found = run(&cluster_with_ca(&data(fixture!("client-rsa.der"))));
    assert!(has(&found, Code::CertificateUnreadable));
}

#[test]
fn a_valid_ca_certificate_gives_nothing() {
    assert_eq!(
        at(
            CLIENT_START + DAY,
            &cluster_with_ca(&data(fixture!("ca.pem")))
        ),
        []
    );
}

#[test]
fn client_certificate_validity_follows_the_time() {
    let text = pair(fixture!("client-rsa.pem"), fixture!("client-rsa.pkcs1.key"));
    let path = path("users[0].user.client-certificate-data");

    let before = at(CLIENT_START - DAY, &text);
    let diagnostic = only(&before, Code::CertificateNotYetValid);
    assert_eq!(
        (diagnostic.path, diagnostic.severity),
        (path.clone(), Severity::Warning)
    );

    assert_eq!(at(CLIENT_START + 365 * DAY, &text), []);

    let window = at(CLIENT_END - 10 * DAY, &text);
    let diagnostic = only(&window, Code::CertificateExpiresSoon);
    assert_eq!(diagnostic.arg_value("days"), Some("10"));
    assert_eq!(diagnostic.severity, Severity::Info);

    let after = at(CLIENT_END + DAY, &text);
    let diagnostic = only(&after, Code::CertificateExpired);
    assert_eq!(
        (diagnostic.path, diagnostic.severity),
        (path, Severity::Warning)
    );
    assert_eq!(after.len(), 1);
}

#[test]
fn the_end_itself_is_still_valid_and_days_round_down() {
    let text = pair(fixture!("client-rsa.pem"), fixture!("client-rsa.pkcs1.key"));
    assert!(!has(&at(CLIENT_END, &text), Code::CertificateExpired));
    let found = at(CLIENT_END - 10 * DAY + 1, &text);
    assert_eq!(
        only(&found, Code::CertificateExpiresSoon).arg_value("days"),
        Some("9")
    );
}

#[test]
fn a_ca_certificate_in_the_window_expires_soon() {
    let found = at(
        CA_END - 10 * DAY,
        &cluster_with_ca(&data(fixture!("ca.pem"))),
    );
    let diagnostic = only(&found, Code::CertificateExpiresSoon);
    assert_eq!(
        diagnostic.path,
        path("clusters[0].cluster.certificate-authority-data")
    );
    assert_eq!(diagnostic.arg_value("days"), Some("10"));
}

#[test]
fn a_bundle_reports_each_state_once() {
    let mut bundle = fixture!("expired.pem").to_vec();
    bundle.extend_from_slice(fixture!("expired.pem"));
    bundle.extend_from_slice(fixture!("ca.pem"));
    let found = at(CA_END - 10 * DAY, &cluster_with_ca(&data(&bundle)));
    assert_eq!(
        codes(&found),
        [Code::CertificateExpired, Code::CertificateExpiresSoon]
    );
}

#[test]
fn the_key_of_another_certificate_is_a_mismatch() {
    let key = fixture!("other-p256.pkcs8.key");
    let found = at(CLIENT_START + DAY, &pair(fixture!("client-p256.pem"), key));
    let diagnostic = only(&found, Code::UserCertKeyMismatch);
    assert_eq!(diagnostic.path, path("users[0].user.client-key-data"));
    assert_eq!(
        diagnostic.related,
        [path("users[0].user.client-certificate-data")]
    );
    assert_eq!(diagnostic.severity, Severity::Error);
    let debug = format!("{found:?}");
    assert!(!debug.contains(&data(key)[..40]), "{debug}");
}

#[test]
fn matching_pairs_give_nothing() {
    let now = CLIENT_START + DAY;
    assert_eq!(
        at(
            now,
            &pair(fixture!("client-rsa.pem"), fixture!("client-rsa.pkcs1.key"))
        ),
        []
    );
    assert_eq!(
        at(
            now,
            &pair(
                fixture!("client-p256.pem"),
                fixture!("client-p256.sec1.key")
            )
        ),
        []
    );
    assert_eq!(
        at(
            now,
            &pair(
                fixture!("client-ed25519.pem"),
                fixture!("client-ed25519.pkcs8.key")
            )
        ),
        []
    );
}

#[test]
fn a_p521_pair_gives_nothing() {
    let found = at(
        CLIENT_START + DAY,
        &pair(
            fixture!("client-p521.pem"),
            fixture!("client-p521.pkcs8.key"),
        ),
    );
    assert_eq!(found, []);
}

#[test]
fn an_encrypted_key_is_unreadable() {
    for key in [
        fixture!("encrypted.legacy.key"),
        fixture!("encrypted.pkcs8.key"),
    ] {
        let found = at(CLIENT_START + DAY, &pair(fixture!("client-rsa.pem"), key));
        let diagnostic = only(&found, Code::UserKeyUnreadable);
        assert_eq!(diagnostic.path, path("users[0].user.client-key-data"));
        assert_eq!(diagnostic.args, [("user", "dev".to_owned())]);
    }
}

#[test]
fn key_data_without_a_key_block_is_unreadable() {
    let found = at(
        CLIENT_START + DAY,
        &pair(fixture!("client-rsa.pem"), fixture!("ca.pem")),
    );
    assert_eq!(codes(&found), [Code::UserKeyUnreadable]);
}

#[test]
fn key_data_with_a_certificate_file_is_checked_alone() {
    let text = user_with(&format!(
        "    client-certificate: dev.crt\n    client-key-data: {}\n",
        data(fixture!("encrypted.pkcs8.key"))
    ));
    assert_eq!(codes(&run(&text)), [Code::UserKeyUnreadable]);
    let text = user_with(&format!(
        "    client-certificate: dev.crt\n    client-key-data: {}\n",
        data(fixture!("client-rsa.pkcs1.key"))
    ));
    assert_eq!(run(&text), []);
}

#[test]
fn key_data_without_a_certificate_is_not_used_by_kubectl() {
    let text = user_with(&format!("    client-key-data: {}\n", data(b"no key")));
    assert_eq!(run(&text), []);
}

#[test]
fn an_unreadable_certificate_does_not_hide_an_unreadable_key() {
    let text = user_with(&format!(
        "    client-certificate-data: YWJj\n    client-key-data: {}\n",
        data(fixture!("encrypted.pkcs8.key"))
    ));
    assert_eq!(
        codes(&run(&text)),
        [Code::CertificateUnreadable, Code::UserKeyUnreadable]
    );
}

#[test]
fn invalid_key_base64_is_reported_on_the_key() {
    let text = user_with(&format!(
        "    client-certificate-data: {}\n    client-key-data: \"a b\"\n",
        data(fixture!("client-rsa.pem"))
    ));
    let found = at(CLIENT_START + DAY, &text);
    let diagnostic = only(&found, Code::Base64Invalid);
    assert_eq!(diagnostic.path, path("users[0].user.client-key-data"));
    assert_eq!(found.len(), 1);
}

/// A fictional JWT with the payload `payload`.
fn jwt(payload: &str) -> String {
    format!(
        "{}.{}.c2ln",
        URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#),
        URL_SAFE_NO_PAD.encode(payload)
    )
}

fn token_codes(token: &str) -> Vec<Code> {
    codes(&run(&user_with(&format!("    token: '{token}'\n"))))
}

#[test]
fn an_expired_jwt_is_a_warning() {
    let token = jwt(&format!(r#"{{"sub":"fictional","exp":{}}}"#, NOW.0 - 3600));
    let found = run(&user_with(&format!("    token: {token}\n")));
    let diagnostic = only(&found, Code::TokenExpired);
    assert_eq!(diagnostic.path, path("users[0].user.token"));
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert_eq!(diagnostic.args, [("user", "dev".to_owned())]);
    assert!(!format!("{found:?}").contains(&token[..20]));
}

#[test]
fn other_tokens_give_nothing() {
    assert_eq!(token_codes("fictional-opaque-token"), []);
    assert_eq!(token_codes(&jwt(r#"{"sub":"fictional"}"#)), []);
    assert_eq!(
        token_codes(&jwt(&format!(r#"{{"exp":{}}}"#, NOW.0 + 3600))),
        []
    );
    assert_eq!(token_codes(&jwt(r#"{"exp":"soon"}"#)), []);
    assert_eq!(token_codes("e30.e30.c2ln"), []);
}

#[test]
fn a_token_that_expires_at_the_time_itself_is_still_valid() {
    assert_eq!(token_codes(&jwt(&format!(r#"{{"exp":{}}}"#, NOW.0))), []);
    assert_eq!(
        token_codes(&jwt(&format!(r#"{{"exp":{}}}"#, NOW.0 - 1))),
        [Code::TokenExpired]
    );
}

#[test]
fn empty_data_fields_give_no_certificate_diagnostic() {
    assert_eq!(run(&cluster_with_ca("")), []);
    let text = user_with(
        "    client-certificate-data: \"\"\n    client-key-data: \"\"\n    token: fictional-opaque-token\n",
    );
    assert_eq!(run(&text), []);
}

#[test]
fn the_key_rule_comes_before_certificate_validity() {
    let found = at(
        CLIENT_START,
        &pair(fixture!("expired.pem"), fixture!("other-p256.pkcs8.key")),
    );
    assert_eq!(
        codes(&found),
        [Code::UserCertKeyMismatch, Code::CertificateExpired]
    );
}
