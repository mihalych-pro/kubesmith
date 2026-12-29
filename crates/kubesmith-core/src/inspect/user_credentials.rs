//! Inspect and validate credential bytes supplied by the caller.

use std::{fmt, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use const_oid::{
    ObjectIdentifier,
    db::{rfc5912, rfc8410},
};
use der::Decode as _;
use pkcs8::PrivateKeyInfoRef;
use sec1::EcPrivateKey;
use serde_json::Value;
use zeroize::Zeroizing;

use super::{
    base64::decode_data_field,
    certificate,
    claims::ClaimText,
    jwt::{self, Claim, SignatureCheck, TimeClaim},
    key_pair::{self, CannotCheckReason, PairCheck, PairInput},
    pem,
    time::{CERTIFICATE_SOON, UnixTime, Validity},
};
use crate::{
    cluster_editor::{MAX_PEM_BYTES, validate_pem},
    i18n::Language,
    model::Secret,
};

pub use super::jwt::{JwtError, MAX_TOKEN_LEN, looks_like_jwt};

/// Upper bound for all decoded JWT segments and for the selected header strings.
pub const MAX_DECODED_JWT_BYTES: usize = MAX_TOKEN_LEN / 4 * 3;
/// Upper bound for the number of top-level payload members.
pub const MAX_JWT_CLAIMS: usize = MAX_DECODED_JWT_BYTES / 5;
/// Upper bound for pretty JSON with a maximum nesting depth of 128 and two-space indentation.
pub const MAX_JWT_PAYLOAD_JSON_BYTES: usize = 16 * 1024 * 1024;

#[cfg(test)]
mod tests;

/// The selected JWT header values. Debug hides their contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JwtHeader {
    pub alg: Option<Secret>,
    pub typ: Option<Secret>,
    pub kid: Option<Secret>,
}

/// The data allowed before the caller asks to see the payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JwtSummary {
    pub header: JwtHeader,
    pub signature: SignatureCheck,
    pub expires: TimeClaim,
    pub issued_at: TimeClaim,
    pub not_before: TimeClaim,
    pub status: Validity,
}

/// Decode the token and return summary fields. The payload stays out of the result.
pub fn jwt_summary(token: &str, now: UnixTime, soon: Duration) -> Result<JwtSummary, JwtError> {
    let report = jwt::inspect(token, now, soon)?;
    Ok(JwtSummary {
        header: JwtHeader {
            alg: report.header.alg.map(Secret::new),
            typ: report.header.typ.map(Secret::new),
            kid: report.header.kid.map(Secret::new),
        },
        signature: report.signature,
        expires: report.expires,
        issued_at: report.issued_at,
        not_before: report.not_before,
        status: report.status,
    })
}

/// A claim in the order in which the parser read it.
#[derive(Clone, PartialEq)]
pub struct JwtClaim(Claim);

impl JwtClaim {
    pub fn name(&self) -> &str {
        &self.0.name
    }

    pub fn value(&self) -> &Value {
        &self.0.value
    }

    /// Return the localized explanation for a recognized claim.
    pub fn text(&self, language: Language) -> Option<ClaimText> {
        self.0.text(language)
    }
}

impl fmt::Debug for JwtClaim {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("JwtClaim(..)")
    }
}

/// Decoded data for an explicit payload request.
#[derive(Clone, PartialEq)]
pub struct JwtPayload {
    pub signature: SignatureCheck,
    claims: Vec<JwtClaim>,
    formatted_json: String,
}

impl JwtPayload {
    pub fn claims(&self) -> &[JwtClaim] {
        &self.claims
    }

    pub fn formatted_json(&self) -> &str {
        &self.formatted_json
    }
}

impl fmt::Debug for JwtPayload {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("JwtPayload")
            .field("signature", &self.signature)
            .finish_non_exhaustive()
    }
}

/// Decode the token for a separate, explicit payload request.
pub fn jwt_payload(token: &str, now: UnixTime, soon: Duration) -> Result<JwtPayload, JwtError> {
    let report = jwt::inspect(token, now, soon)?;
    Ok(JwtPayload {
        signature: report.signature,
        claims: report.claims.into_iter().map(JwtClaim).collect(),
        formatted_json: report.payload_json,
    })
}

/// The combined limit for the certificate and key as decoded PEM.
pub const MAX_MATERIAL_BYTES: usize = MAX_PEM_BYTES;

const MAX_ENCODED_INPUT_BYTES: usize = 8 * 1024 * 1024;

/// Explicit input bytes. A file path cannot select material.
#[derive(Clone, Copy)]
pub enum Material<'a> {
    Pem(&'a [u8]),
    Base64(&'a str),
}

impl fmt::Debug for Material<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Pem(_) => "Pem(..)",
            Self::Base64(_) => "Base64(..)",
        })
    }
}

/// A refusal without certificate or key content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportError {
    TooLarge,
    Certificate,
    Key(CannotCheckReason),
    PairMismatch,
}

impl fmt::Display for ImportError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::TooLarge => "the combined credential material is too large",
            Self::Certificate => "the input is not a certificate bundle",
            Self::Key(_) => "the input is not a readable unencrypted private key",
            Self::PairMismatch => "the client certificate and private key do not match",
        })
    }
}

impl std::error::Error for ImportError {}

/// The outcome of comparing the supplied embedded materials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairStatus {
    /// At least one half is missing or is configured by path.
    Incomplete,
    Match,
    Mismatch,
    Unavailable {
        input: PairInput,
        reason: CannotCheckReason,
    },
}

/// Validated material. Only an explicit caller can extract the bytes for Apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedCredentials {
    pub certificate_data: Option<Secret>,
    pub key_data: Option<Secret>,
    pub pair: PairStatus,
}

/// Admit a candidate group and encode each provided input for its kubeconfig data field.
///
/// Pass both embedded halves to verify a pair. When one field is a path the caller can pass
/// `None` for that half. A known mismatch refuses the whole import.
pub fn import_credentials(
    certificate: Option<Material<'_>>,
    key: Option<Material<'_>>,
) -> Result<ImportedCredentials, ImportError> {
    let bytes = CredentialBytes::read(certificate, key)?;
    let pair = bytes.pair();
    if pair == PairStatus::Mismatch {
        return Err(ImportError::PairMismatch);
    }
    Ok(ImportedCredentials {
        certificate_data: bytes.certificate.as_ref().map(MaterialBytes::encode),
        key_data: bytes.key.as_ref().map(MaterialBytes::encode),
        pair,
    })
}

/// Safe fields for the certificate card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateSummary {
    pub count: usize,
    pub common_name: Option<Secret>,
    pub not_before: UnixTime,
    pub not_after: UnixTime,
    pub status: Validity,
    pub any_expired: bool,
}

/// An explicit inspection response. It carries no PEM, key data or paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialInspection {
    pub certificate: Option<CertificateSummary>,
    pub pair: PairStatus,
}

/// Inspect the given embedded materials. Report a readable mismatch without changing data.
pub fn inspect_credentials(
    certificate: Option<Material<'_>>,
    key: Option<Material<'_>>,
    now: UnixTime,
) -> Result<CredentialInspection, ImportError> {
    let bytes = CredentialBytes::read(certificate, key)?;
    let summary = bytes
        .certificate
        .as_ref()
        .map(|certificate| certificate_summary(certificate.as_slice(), now))
        .transpose()?;
    Ok(CredentialInspection {
        certificate: summary,
        pair: bytes.pair(),
    })
}

fn certificate_summary(input: &[u8], now: UnixTime) -> Result<CertificateSummary, ImportError> {
    let report =
        certificate::inspect(input, now, CERTIFICATE_SOON).map_err(|_| ImportError::Certificate)?;
    let first = report
        .certificates
        .first()
        .ok_or(ImportError::Certificate)?;
    Ok(CertificateSummary {
        count: report.certificates.len(),
        common_name: first.certificate.common_name.as_ref().map(Secret::new),
        not_before: first.certificate.not_before,
        not_after: first.certificate.not_after,
        status: first.validity,
        any_expired: report.any_expired,
    })
}

struct CredentialBytes<'a> {
    certificate: Option<MaterialBytes<'a>>,
    key: Option<MaterialBytes<'a>>,
}

impl<'a> CredentialBytes<'a> {
    fn read(
        certificate: Option<Material<'a>>,
        key: Option<Material<'a>>,
    ) -> Result<Self, ImportError> {
        let raw_len = certificate
            .map_or(0, Material::input_len)
            .saturating_add(key.map_or(0, Material::input_len));
        if raw_len > MAX_ENCODED_INPUT_BYTES {
            return Err(ImportError::TooLarge);
        }

        let certificate_len = certificate
            .map(|material| material.decoded_len(ImportError::Certificate))
            .transpose()?
            .unwrap_or_default();
        let unreadable_key = ImportError::Key(CannotCheckReason::Unreadable);
        let key_len = key
            .map(|material| material.decoded_len(unreadable_key))
            .transpose()?
            .unwrap_or_default();
        if certificate_len.saturating_add(key_len) > MAX_MATERIAL_BYTES {
            return Err(ImportError::TooLarge);
        }

        let certificate = certificate
            .map(|material| material.decode(ImportError::Certificate))
            .transpose()?;
        let key = key
            .map(|material| material.decode(unreadable_key))
            .transpose()?;
        if let Some(certificate) = &certificate {
            validate_pem(certificate.as_slice()).map_err(|_| ImportError::Certificate)?;
        }
        if let Some(key) = &key {
            validate_key(key.as_slice()).map_err(ImportError::Key)?;
        }
        Ok(Self { certificate, key })
    }

    fn pair(&self) -> PairStatus {
        let (Some(certificate), Some(key)) = (&self.certificate, &self.key) else {
            return PairStatus::Incomplete;
        };
        match key_pair::check(certificate.as_slice(), key.as_slice()) {
            PairCheck::Match => PairStatus::Match,
            PairCheck::Mismatch => PairStatus::Mismatch,
            PairCheck::CannotCheck { input, reason } => PairStatus::Unavailable { input, reason },
        }
    }
}

enum MaterialBytes<'a> {
    Borrowed(&'a [u8]),
    Decoded(Zeroizing<Vec<u8>>),
}

impl MaterialBytes<'_> {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Borrowed(bytes) => bytes,
            Self::Decoded(bytes) => bytes,
        }
    }

    fn encode(&self) -> Secret {
        Secret::new(STANDARD.encode(self.as_slice()))
    }
}

impl<'a> Material<'a> {
    fn input_len(self) -> usize {
        match self {
            Self::Pem(bytes) => bytes.len(),
            Self::Base64(text) => text.len(),
        }
    }

    // Count decoded bytes before allocating either decoded buffer. The decoder checks syntax.
    fn decoded_len(self, invalid: ImportError) -> Result<usize, ImportError> {
        let Self::Base64(encoded) = self else {
            return Ok(self.input_len());
        };

        let mut size = 0;
        let mut padding = 0;
        for byte in encoded
            .bytes()
            .filter(|byte| !matches!(byte, b'\r' | b'\n'))
        {
            size += 1;
            padding = if byte == b'=' { padding + 1 } else { 0 };
        }

        if size == 0 || size % 4 != 0 || padding > 2 {
            return Err(invalid);
        }
        Ok(size / 4 * 3 - padding)
    }

    fn decode(self, invalid: ImportError) -> Result<MaterialBytes<'a>, ImportError> {
        match self {
            Self::Pem(bytes) => Ok(MaterialBytes::Borrowed(bytes)),
            Self::Base64(text) => decode_data_field(text)
                .map(MaterialBytes::Decoded)
                .map_err(|_| invalid),
        }
    }
}

// Permit one complete unencrypted PKCS#8, RSA or EC PEM block and blank lines.
fn validate_key(input: &[u8]) -> Result<(), CannotCheckReason> {
    let mut lines = input
        .split(|&byte| byte == b'\n')
        .map(pem::trim_line_end)
        .filter(|line| !line.is_empty());

    let end: &[u8] = match lines.next() {
        Some(b"-----BEGIN PRIVATE KEY-----") => b"-----END PRIVATE KEY-----",
        Some(b"-----BEGIN RSA PRIVATE KEY-----") => b"-----END RSA PRIVATE KEY-----",
        Some(b"-----BEGIN EC PRIVATE KEY-----") => b"-----END EC PRIVATE KEY-----",
        Some(b"-----BEGIN ENCRYPTED PRIVATE KEY-----") => return Err(CannotCheckReason::Encrypted),
        Some(_) => return Err(CannotCheckReason::Unreadable),
        None => return Err(CannotCheckReason::NotFound),
    };
    if lines.next_back() != Some(end) {
        return Err(CannotCheckReason::Unreadable);
    }

    if !lines.all(|line| {
        line.iter().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b' ' | b'\t')
        })
    }) {
        let encrypted = pem::blocks(input)
            .first()
            .is_some_and(|block| block.is_encrypted());
        return Err(if encrypted {
            CannotCheckReason::Encrypted
        } else {
            CannotCheckReason::Unreadable
        });
    }

    let blocks = pem::blocks(input);
    let [block] = blocks.as_slice() else {
        return Err(CannotCheckReason::Unreadable);
    };
    let der = block.decode().map_err(|_| CannotCheckReason::Unreadable)?;
    require_tls_key_type(&der)?;
    key_pair::read_key(input)
}

fn require_tls_key_type(der: &[u8]) -> Result<(), CannotCheckReason> {
    if let Ok(info) = PrivateKeyInfoRef::from_der(der) {
        return match info.algorithm.oid {
            rfc5912::RSA_ENCRYPTION | rfc8410::ID_ED_25519 => Ok(()),
            rfc5912::ID_EC_PUBLIC_KEY => {
                let outer_curve = info
                    .algorithm
                    .parameters
                    .and_then(|parameters| parameters.decode_as::<ObjectIdentifier>().ok());
                let key = EcPrivateKey::from_der(info.private_key.as_bytes())
                    .map_err(|_| CannotCheckReason::Unreadable)?;
                require_tls_curve(&key, outer_curve)
            }
            _ => Err(CannotCheckReason::Unsupported),
        };
    }

    if let Ok(key) = EcPrivateKey::from_der(der) {
        return require_tls_curve(&key, None);
    }
    // The pair inspector parses the remaining PKCS#1 form.
    Ok(())
}

fn require_tls_curve(
    key: &EcPrivateKey<'_>,
    outer_curve: Option<ObjectIdentifier>,
) -> Result<(), CannotCheckReason> {
    let curve = outer_curve.or_else(|| {
        key.parameters
            .and_then(|parameters| parameters.named_curve())
    });
    match curve {
        Some(
            rfc5912::SECP_224_R_1
            | rfc5912::SECP_256_R_1
            | rfc5912::SECP_384_R_1
            | rfc5912::SECP_521_R_1,
        ) => Ok(()),
        Some(_) => Err(CannotCheckReason::Unsupported),
        None => Err(CannotCheckReason::Unreadable),
    }
}
