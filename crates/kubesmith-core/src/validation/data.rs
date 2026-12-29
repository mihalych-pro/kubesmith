//! The rules of certificate, key and token values, built on `kubesmith_core::inspect`.
//!
//! kubectl decodes each `*-data` field as base64 when it loads the file. When it connects, Go
//! `x509.CertPool.AppendCertsFromPEM` reads the CA data and `tls.X509KeyPair` reads the client
//! certificate and key (client-go `transport/transport.go` lines 264-300, Go 1.27.5
//! `crypto/tls/tls.go` lines 262-333). Both need PEM text. No diagnostic holds decoded bytes.

use super::{Code, Diagnostic, is_set};
use crate::inspect::base64::decode_data_field;
use crate::inspect::certificate;
use crate::inspect::jwt::{self, TimeClaim};
use crate::inspect::key_pair::{self, CannotCheckReason, PairCheck, PairInput};
use crate::inspect::pem;
use crate::inspect::time::{CERTIFICATE_SOON, TOKEN_SOON, UnixTime, Validity};
use crate::model::{AuthInfo, Cluster};
use crate::yaml::YamlPath;

/// The seconds of one day.
const DAY_SECONDS: i64 = 24 * 60 * 60;

/// Return the data rules of a cluster whose mapping is at `at`.
pub(super) fn cluster(at: &YamlPath, cluster: &Cluster, now: UnixTime) -> Vec<Diagnostic> {
    let mut found = Vec::new();
    let Some(bytes) = decode(
        at,
        "certificate-authority-data",
        cluster.certificate_authority_data.as_deref(),
        &mut found,
    ) else {
        return found;
    };
    match certificates(at, "certificate-authority-data", &bytes, now) {
        Ok(validity) => found.extend(validity),
        Err(unreadable) => found.push(unreadable),
    }
    found
}

/// Return the data rules of the user `name` whose mapping is at `at`.
pub(super) fn user(at: &YamlPath, name: &str, user: &AuthInfo, now: UnixTime) -> Vec<Diagnostic> {
    let mut found = Vec::new();
    let certificate = decode(
        at,
        "client-certificate-data",
        user.client_certificate_data.as_deref(),
        &mut found,
    );
    let key_text = user.client_key_data.as_ref().map(|key| key.expose());
    let key = decode(at, "client-key-data", key_text, &mut found);

    let mut validity = Vec::new();
    let mut readable_certificate = None;
    if let Some(bytes) = &certificate {
        match certificates(at, "client-certificate-data", bytes, now) {
            Ok(diagnostics) => {
                validity = diagnostics;
                readable_certificate = Some(bytes.as_slice());
            }
            Err(unreadable) => found.push(unreadable),
        }
    }
    // kubectl uses the key only together with a client certificate (client-go
    // `transport/config.go` `HasCertAuth`).
    let has_certificate = is_set(&user.client_certificate) || is_set(&user.client_certificate_data);
    if has_certificate && let Some(key) = &key {
        found.extend(key_rule(at, name, readable_certificate, key));
    }
    found.extend(validity);
    found.extend(token(at, name, user, now));
    found
}

/// Decode the `*-data` field `key` below `at`. A value that kubectl refuses adds
/// `base64-invalid` to `found`. An absent or empty value gives `None`.
fn decode(
    at: &YamlPath,
    key: &'static str,
    text: Option<&str>,
    found: &mut Vec<Diagnostic>,
) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    let text = text.filter(|text| !text.is_empty())?;
    match decode_data_field(text) {
        Ok(bytes) => Some(bytes),
        Err(_) => {
            found.push(Diagnostic::new(Code::Base64Invalid, at.clone().key(key)).arg("field", key));
            None
        }
    }
}

/// Read the certificates of the decoded field `key`. Return the validity diagnostics, or
/// `certificate-unreadable` when the bytes hold no readable PEM certificate.
///
/// Each validity state gives at most one diagnostic per field, for the first certificate in it.
fn certificates(
    at: &YamlPath,
    key: &'static str,
    bytes: &[u8],
    now: UnixTime,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    let path = at.clone().key(key);
    let unreadable =
        || Diagnostic::new(Code::CertificateUnreadable, path.clone()).arg("field", key);
    if !pem::has_pem_marker(bytes) {
        return Err(unreadable());
    }
    let inspection =
        certificate::inspect(bytes, now, CERTIFICATE_SOON).map_err(|_| unreadable())?;
    let states = [
        (Validity::Expired, Code::CertificateExpired),
        (Validity::NotYetValid, Code::CertificateNotYetValid),
        (Validity::ExpiresSoon, Code::CertificateExpiresSoon),
    ];
    let diagnostics = states
        .into_iter()
        .filter_map(|(state, code)| {
            let first = inspection
                .certificates
                .iter()
                .find(|status| status.validity == state)?;
            let diagnostic = Diagnostic::new(code, path.clone()).arg("field", key);
            Some(if state == Validity::ExpiresSoon {
                diagnostic.arg("days", (first.remaining_seconds / DAY_SECONDS).to_string())
            } else {
                diagnostic
            })
        })
        .collect();
    Ok(diagnostics)
}

/// Return the rule of the client key: a key that does not belong to the certificate, or a key
/// block that kubectl cannot read. `certificate` is the readable client certificate data, if
/// any. A key type that the pair check does not support gives nothing.
fn key_rule(
    at: &YamlPath,
    name: &str,
    certificate: Option<&[u8]>,
    key: &[u8],
) -> Option<Diagnostic> {
    let key_path = at.clone().key("client-key-data");
    let unreadable =
        || Some(Diagnostic::new(Code::UserKeyUnreadable, key_path.clone()).arg("user", name));
    let result = match certificate {
        Some(certificate) => key_pair::check(certificate, key),
        None => match key_pair::read_key(key) {
            Ok(()) => return None,
            Err(reason) => PairCheck::CannotCheck {
                input: PairInput::Key,
                reason,
            },
        },
    };
    match result {
        PairCheck::Match => None,
        PairCheck::Mismatch => Some(
            Diagnostic::new(Code::UserCertKeyMismatch, key_path.clone())
                .related(at.clone().key("client-certificate-data"))
                .arg("user", name),
        ),
        PairCheck::CannotCheck {
            input: PairInput::Key,
            reason: CannotCheckReason::Unsupported,
        } => None,
        PairCheck::CannotCheck {
            input: PairInput::Key,
            ..
        } => unreadable(),
        PairCheck::CannotCheck {
            input: PairInput::Certificate,
            ..
        } => key_pair::read_key(key).err().and_then(|_| unreadable()),
    }
}

/// Return `token-expired` when the token is a JWT whose `exp` is before `now`.
fn token(at: &YamlPath, name: &str, user: &AuthInfo, now: UnixTime) -> Option<Diagnostic> {
    let token = user.token.as_ref()?.expose();
    if !jwt::looks_like_jwt(token) {
        return None;
    }
    let inspection = jwt::inspect(token, now, TOKEN_SOON).ok()?;
    let TimeClaim::At { time, .. } = inspection.expires else {
        return None;
    };
    (time < now)
        .then(|| Diagnostic::new(Code::TokenExpired, at.clone().key("token")).arg("user", name))
}
