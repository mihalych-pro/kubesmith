//! Strict admission for an explicit certificate import.

use super::{Field, Problem, Reason};
use crate::inspect::{
    certificate,
    time::{CERTIFICATE_SOON, UnixTime},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::fmt;

pub const MAX_PEM_BYTES: usize = 3 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub enum Bundle {
    Pem(String),
    Base64(String),
}

impl fmt::Debug for Bundle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Bundle(..)")
    }
}

impl Bundle {
    pub(super) fn encode(&self) -> Result<String, Problem> {
        let field = Field::CertificateAuthorityData;
        let invalid = field.problem(Reason::Invalid);
        let decoded;
        let bytes = match self {
            Self::Pem(text) => text.as_bytes(),
            Self::Base64(text) => {
                let length = text.bytes().filter(|b| !matches!(b, b'\r' | b'\n')).count();
                if length > MAX_PEM_BYTES / 3 * 4 {
                    return Err(field.problem(Reason::TooLarge));
                }
                decoded = certificate::decode_data_field(text).map_err(|_| invalid)?;
                decoded.as_slice()
            }
        };
        validate_pem(bytes)?;
        Ok(STANDARD.encode(bytes))
    }
}

/// Check the complete bundle before passing selected bytes to the editor.
pub fn validate_pem(bytes: &[u8]) -> Result<(), Problem> {
    let field = Field::CertificateAuthorityData;
    let invalid = field.problem(Reason::Invalid);
    if bytes.len() > MAX_PEM_BYTES {
        return Err(field.problem(Reason::TooLarge));
    }
    if !certificate_blocks_only(bytes) {
        return Err(invalid);
    }
    certificate::read_certificates(bytes).map_err(|_| invalid)?;
    Ok(())
}

// The general inspector can skip text, incomplete blocks and blocks with headers.
fn certificate_blocks_only(bytes: &[u8]) -> bool {
    let mut inside = false;
    for line in bytes.split(|&byte| byte == b'\n') {
        let line = crate::inspect::pem::trim_line_end(line);
        match line {
            b"-----BEGIN CERTIFICATE-----" if !inside => inside = true,
            b"-----END CERTIFICATE-----" if inside => inside = false,
            b"" => {}
            _ if inside
                && line.iter().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b' ' | b'\t')
                }) => {}
            _ => return false,
        }
    }
    !inside
}

#[derive(Clone, PartialEq, Eq)]
pub struct Certificate {
    pub count: usize,
    pub common_name: Option<String>,
    pub not_before: UnixTime,
    pub not_after: UnixTime,
    pub expired: bool,
}

impl fmt::Debug for Certificate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Certificate(..)")
    }
}

impl Certificate {
    pub(super) fn summary(data: &str, now: UnixTime) -> Option<Self> {
        let report = certificate::inspect_data_field(data, now, CERTIFICATE_SOON).ok()?;
        let first = &report.certificates.first()?.certificate;
        Some(Self {
            count: report.certificates.len(),
            common_name: first.common_name.clone(),
            not_before: first.not_before,
            not_after: first.not_after,
            expired: report.any_expired,
        })
    }
}
