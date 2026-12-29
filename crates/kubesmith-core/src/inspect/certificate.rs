//! The certificate inspector: certificates and bundles from PEM, DER and `*-data` text.
//!
//! The reading follows client-go: every `CERTIFICATE` block without headers is read, and text
//! and blocks of other types between them are skipped. Unlike client-go, a `CERTIFICATE` block
//! that does not parse is an error, because the user must see a wrong CA bundle.

use std::fmt;
use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use const_oid::ObjectIdentifier;
use const_oid::db::{rfc4519, rfc5280, rfc5912, rfc8410};
use der::Decode as _;
use der::asn1::UintRef;
use sha2::{Digest as _, Sha256};
use x509_cert::Certificate;
use x509_cert::ext::pkix::name::DirectoryString;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{
    ExtendedKeyUsage as ExtendedKeyUsageExtension, KeyUsage as KeyUsageExtension, SubjectAltName,
};
use x509_cert::name::Name;
use x509_cert::spki::SubjectPublicKeyInfoOwned;

use super::base64::Base64Error;
pub use super::base64::decode_data_field;
use super::pem;
use super::time::{UnixTime, Validity};

/// The PEM label of a certificate block.
const CERTIFICATE_LABEL: &str = "CERTIFICATE";
/// The first byte of a DER `SEQUENCE`.
const DER_SEQUENCE: u8 = 0x30;

/// The facts of one certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateInfo {
    /// The subject as RFC 4514 text, last RDN first (`CN=jane,O=ops,O=dev`).
    pub subject: String,
    /// The issuer as RFC 4514 text, last RDN first.
    pub issuer: String,
    /// The last common name of the subject in certificate order. Go `crypto/x509` keeps the last
    /// one, and Kubernetes reads it as the user name.
    pub common_name: Option<String>,
    /// The organizations of the subject in certificate order. Kubernetes reads them as groups.
    pub organizations: Vec<String>,
    /// The subject alternative names in certificate order.
    pub alt_names: Vec<AltName>,
    /// The serial number as uppercase hex without a sign byte, as `openssl x509 -serial` writes it.
    pub serial_number: String,
    /// The start of the validity.
    pub not_before: UnixTime,
    /// The end of the validity. The certificate is still valid at this second.
    pub not_after: UnixTime,
    /// The key usages of the key usage extension. Empty without the extension.
    pub key_usage: Vec<KeyUsage>,
    /// The extended key usages in certificate order. Empty without the extension.
    pub extended_key_usage: Vec<ExtendedKeyUsage>,
    /// The type of the public key.
    pub public_key: PublicKeyType,
    /// The SHA-256 fingerprint of the DER bytes as uppercase hex pairs joined with `:`, as
    /// `openssl x509 -fingerprint -sha256` writes it.
    pub fingerprint_sha256: String,
}

/// A subject alternative name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AltName {
    /// A DNS name.
    Dns(String),
    /// An IP address.
    Ip(IpAddr),
    /// An email address.
    Email(String),
    /// A URI.
    Uri(String),
    /// A name of another kind, for example a directory name.
    Other,
}

/// A usage of the key usage extension (RFC 5280 4.2.1.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyUsage {
    DigitalSignature,
    ContentCommitment,
    KeyEncipherment,
    DataEncipherment,
    KeyAgreement,
    KeyCertSign,
    CrlSign,
    EncipherOnly,
    DecipherOnly,
}

/// A usage of the extended key usage extension (RFC 5280 4.2.1.12).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExtendedKeyUsage {
    /// TLS server authentication.
    ServerAuth,
    /// TLS client authentication.
    ClientAuth,
    /// Another usage, as a dotted OID.
    Other(String),
}

/// The type of a public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicKeyType {
    /// An RSA key with its modulus size in bits.
    Rsa {
        /// The number of bits of the modulus.
        bits: usize,
    },
    /// An ECDSA key on a named curve.
    Ecdsa {
        /// The curve of the key.
        curve: Curve,
    },
    /// An Ed25519 key.
    Ed25519,
    /// Another key type, with the dotted OID of its algorithm.
    Other {
        /// The dotted OID of the algorithm.
        algorithm: String,
    },
}

/// The curve of an ECDSA key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Curve {
    P256,
    P384,
    P521,
    /// Another curve, with its dotted OID, or an empty text when the key names no curve.
    Other(String),
}

/// The certificates of an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificates {
    /// The certificates in input order.
    pub certificates: Vec<CertificateInfo>,
    /// The number of PEM blocks that are not read: other labels and blocks with headers.
    pub skipped_blocks: usize,
}

/// One certificate with its status at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateStatus {
    /// The facts of the certificate.
    pub certificate: CertificateInfo,
    /// The validity status.
    pub validity: Validity,
    /// The seconds from the passed time to the end of the validity. Negative after the end.
    pub remaining_seconds: i64,
}

/// The result of an inspection of certificates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspection {
    /// The certificates in input order with their status.
    pub certificates: Vec<CertificateStatus>,
    /// The number of PEM blocks that are not read: other labels and blocks with headers.
    pub skipped_blocks: usize,
    /// True when at least one certificate is expired.
    pub any_expired: bool,
}

/// The reason why an input gives no certificates. No variant holds input text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateError {
    /// The input holds no `CERTIFICATE` block and is not DER.
    NoCertificate {
        /// The number of PEM blocks that are not read.
        skipped_blocks: usize,
    },
    /// The body of the `CERTIFICATE` block that starts at `line` is not valid base64.
    BlockEncoding {
        /// The number of the `BEGIN` line, starting at 1.
        line: usize,
        /// The base64 problem. Its offset counts from the start of the block body.
        error: Base64Error,
    },
    /// A certificate does not parse as X.509.
    Unreadable {
        /// The number of the `BEGIN` line of its block, starting at 1. `None` for DER input.
        line: Option<usize>,
    },
    /// The text of a `*-data` field is not valid base64.
    DataField(Base64Error),
}

impl fmt::Display for CertificateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCertificate { .. } => formatter.write_str("the input holds no certificate"),
            Self::BlockEncoding { line, error } => {
                write!(formatter, "the certificate block at line {line}: {error}")
            }
            Self::Unreadable { line: Some(line) } => {
                write!(
                    formatter,
                    "the certificate block at line {line} is not a valid certificate"
                )
            }
            Self::Unreadable { line: None } => {
                formatter.write_str("the input is not a valid DER certificate")
            }
            Self::DataField(error) => write!(formatter, "the data field: {error}"),
        }
    }
}

impl std::error::Error for CertificateError {}

/// Read every certificate of `input`: PEM text with `CERTIFICATE` blocks, or one DER certificate.
///
/// Input without the text `-----BEGIN` that starts with a DER `SEQUENCE` byte reads as DER.
pub fn read_certificates(input: &[u8]) -> Result<Certificates, CertificateError> {
    let (ders, skipped_blocks) = certificate_ders(input, HeaderBlocks::Skip)?;
    let certificates = ders
        .iter()
        .map(|(der, line)| describe(der).ok_or(CertificateError::Unreadable { line: *line }))
        .collect::<Result<_, _>>()?;
    Ok(Certificates {
        certificates,
        skipped_blocks,
    })
}

/// Return the validity status of `certificate` at `now` with the "expires soon" window `soon`.
pub fn validity(certificate: &CertificateInfo, now: UnixTime, soon: Duration) -> Validity {
    Validity::at(
        now,
        soon,
        Some(certificate.not_before),
        Some(certificate.not_after),
    )
}

/// Read every certificate of `input` and give each its status at `now`.
pub fn inspect(
    input: &[u8],
    now: UnixTime,
    soon: Duration,
) -> Result<Inspection, CertificateError> {
    let read = read_certificates(input)?;
    let certificates: Vec<_> = read
        .certificates
        .into_iter()
        .map(|certificate| CertificateStatus {
            validity: validity(&certificate, now, soon),
            remaining_seconds: certificate.not_after.seconds_from(now),
            certificate,
        })
        .collect();
    let any_expired = certificates
        .iter()
        .any(|status| status.validity == Validity::Expired);
    Ok(Inspection {
        certificates,
        skipped_blocks: read.skipped_blocks,
        any_expired,
    })
}

/// Decode the base64 text of a `*-data` field and inspect the certificates in it.
pub fn inspect_data_field(
    text: &str,
    now: UnixTime,
    soon: Duration,
) -> Result<Inspection, CertificateError> {
    let bytes = decode_data_field(text).map_err(CertificateError::DataField)?;
    inspect(&bytes, now, soon)
}

/// Return the subject public key info of the first certificate of `input`.
///
/// A `CERTIFICATE` block with headers counts, as in Go `tls.X509KeyPair`.
pub(crate) fn first_public_key(
    input: &[u8],
) -> Result<SubjectPublicKeyInfoOwned, CertificateError> {
    let (ders, _) = certificate_ders(input, HeaderBlocks::Read)?;
    let (der, line) = ders
        .first()
        .ok_or(CertificateError::NoCertificate { skipped_blocks: 0 })?;
    Certificate::from_der(der)
        .map(|certificate| {
            certificate
                .tbs_certificate()
                .subject_public_key_info()
                .clone()
        })
        .map_err(|_| CertificateError::Unreadable { line: *line })
}

/// The DER bytes of one certificate with the `BEGIN` line of its block.
type LocatedDer = (Vec<u8>, Option<usize>);

/// What the reader does with a `CERTIFICATE` block that has headers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HeaderBlocks {
    /// Skip and count the block, as Go `x509.CertPool.AppendCertsFromPEM` does for a CA bundle.
    Skip,
    /// Read the block, as Go `tls.X509KeyPair` does for a client certificate.
    Read,
}

/// Return the DER bytes of every certificate of `input` and the number of skipped PEM blocks.
fn certificate_ders(
    input: &[u8],
    header_blocks: HeaderBlocks,
) -> Result<(Vec<LocatedDer>, usize), CertificateError> {
    if !pem::has_pem_marker(input) {
        return match input.first() {
            Some(&DER_SEQUENCE) => Ok((vec![(input.to_vec(), None)], 0)),
            _ => Err(CertificateError::NoCertificate { skipped_blocks: 0 }),
        };
    }
    let mut ders = Vec::new();
    let mut skipped_blocks = 0;
    for block in pem::blocks(input) {
        let skip_headers = header_blocks == HeaderBlocks::Skip && block.has_headers();
        if block.label() != CERTIFICATE_LABEL || skip_headers {
            skipped_blocks += 1;
            continue;
        }
        let line = block.line();
        let der = block
            .decode()
            .map_err(|error| CertificateError::BlockEncoding { line, error })?;
        ders.push((der.to_vec(), Some(line)));
    }
    if ders.is_empty() {
        return Err(CertificateError::NoCertificate { skipped_blocks });
    }
    Ok((ders, skipped_blocks))
}

/// Return the facts of the certificate in `der`, or `None` when it does not parse.
fn describe(der: &[u8]) -> Option<CertificateInfo> {
    let certificate = Certificate::from_der(der).ok()?;
    let tbs = certificate.tbs_certificate();
    let subject = tbs.subject();
    let key_usage = tbs
        .get_extension::<KeyUsageExtension>()
        .ok()?
        .map(|(_, usage)| key_usages(&usage))
        .unwrap_or_default();
    let extended_key_usage = tbs
        .get_extension::<ExtendedKeyUsageExtension>()
        .ok()?
        .map(|(_, usage)| usage.0.iter().map(extended_key_usage).collect())
        .unwrap_or_default();
    let alt_names = tbs
        .get_extension::<SubjectAltName>()
        .ok()?
        .map(|(_, names)| names.0.iter().map(alt_name).collect())
        .unwrap_or_default();
    Some(CertificateInfo {
        subject: subject.to_string(),
        issuer: tbs.issuer().to_string(),
        common_name: attribute_values(subject, rfc4519::COMMON_NAME).pop(),
        organizations: attribute_values(subject, rfc4519::ORGANIZATION_NAME),
        alt_names,
        serial_number: serial_hex(tbs.serial_number().as_bytes()),
        not_before: unix_time(tbs.validity().not_before),
        not_after: unix_time(tbs.validity().not_after),
        key_usage,
        extended_key_usage,
        public_key: public_key_type(tbs.subject_public_key_info()),
        fingerprint_sha256: fingerprint(der),
    })
}

/// Return the text values of the attributes `oid` of `name` in certificate order.
fn attribute_values(name: &Name, oid: ObjectIdentifier) -> Vec<String> {
    name.iter()
        .filter(|attribute| attribute.oid == oid)
        .filter_map(|attribute| DirectoryString::try_from(&attribute.value).ok())
        .map(|value| value.value().into_owned())
        .collect()
}

/// Return the usages that the key usage extension sets, in RFC 5280 order.
fn key_usages(usage: &KeyUsageExtension) -> Vec<KeyUsage> {
    [
        (usage.digital_signature(), KeyUsage::DigitalSignature),
        (usage.non_repudiation(), KeyUsage::ContentCommitment),
        (usage.key_encipherment(), KeyUsage::KeyEncipherment),
        (usage.data_encipherment(), KeyUsage::DataEncipherment),
        (usage.key_agreement(), KeyUsage::KeyAgreement),
        (usage.key_cert_sign(), KeyUsage::KeyCertSign),
        (usage.crl_sign(), KeyUsage::CrlSign),
        (usage.encipher_only(), KeyUsage::EncipherOnly),
        (usage.decipher_only(), KeyUsage::DecipherOnly),
    ]
    .into_iter()
    .filter_map(|(set, usage)| set.then_some(usage))
    .collect()
}

/// Return the extended key usage of `oid`.
fn extended_key_usage(oid: &ObjectIdentifier) -> ExtendedKeyUsage {
    match *oid {
        rfc5280::ID_KP_SERVER_AUTH => ExtendedKeyUsage::ServerAuth,
        rfc5280::ID_KP_CLIENT_AUTH => ExtendedKeyUsage::ClientAuth,
        other => ExtendedKeyUsage::Other(other.to_string()),
    }
}

/// Return the alternative name of `name`.
fn alt_name(name: &GeneralName) -> AltName {
    match name {
        GeneralName::DnsName(dns) => AltName::Dns(dns.to_string()),
        GeneralName::Rfc822Name(email) => AltName::Email(email.to_string()),
        GeneralName::UniformResourceIdentifier(uri) => AltName::Uri(uri.to_string()),
        GeneralName::IpAddress(octets) => {
            ip_address(octets.as_bytes()).map_or(AltName::Other, AltName::Ip)
        }
        _ => AltName::Other,
    }
}

/// Return the IP address of 4 or 16 bytes.
fn ip_address(bytes: &[u8]) -> Option<IpAddr> {
    if let Ok(octets) = <[u8; 4]>::try_from(bytes) {
        return Some(IpAddr::V4(Ipv4Addr::from(octets)));
    }
    <[u8; 16]>::try_from(bytes)
        .ok()
        .map(|octets| IpAddr::V6(Ipv6Addr::from(octets)))
}

/// Return the type of the public key of `info`.
fn public_key_type(info: &SubjectPublicKeyInfoOwned) -> PublicKeyType {
    match info.algorithm.oid {
        rfc5912::RSA_ENCRYPTION => rsa_bits(info.subject_public_key.raw_bytes()).map_or_else(
            || PublicKeyType::Other {
                algorithm: rfc5912::RSA_ENCRYPTION.to_string(),
            },
            |bits| PublicKeyType::Rsa { bits },
        ),
        rfc5912::ID_EC_PUBLIC_KEY => PublicKeyType::Ecdsa {
            curve: curve_of(
                info.algorithm
                    .parameters
                    .as_ref()
                    .and_then(|parameters| parameters.decode_as::<ObjectIdentifier>().ok()),
            ),
        },
        rfc8410::ID_ED_25519 => PublicKeyType::Ed25519,
        other => PublicKeyType::Other {
            algorithm: other.to_string(),
        },
    }
}

/// Return the curve of a named curve OID.
pub(crate) fn curve_of(oid: Option<ObjectIdentifier>) -> Curve {
    match oid {
        Some(rfc5912::SECP_256_R_1) => Curve::P256,
        Some(rfc5912::SECP_384_R_1) => Curve::P384,
        Some(rfc5912::SECP_521_R_1) => Curve::P521,
        Some(other) => Curve::Other(other.to_string()),
        None => Curve::Other(String::new()),
    }
}

/// Return the modulus size in bits of a DER `RSAPublicKey`.
fn rsa_bits(der: &[u8]) -> Option<usize> {
    let key = pkcs1::RsaPublicKey::<UintRef<'_>>::from_der(der).ok()?;
    let modulus = key.modulus.as_bytes();
    let first = modulus.first()?;
    Some(modulus.len() * 8 - first.leading_zeros() as usize)
}

/// Return the serial number bytes as uppercase hex without leading zero bytes.
fn serial_hex(bytes: &[u8]) -> String {
    let start = bytes
        .iter()
        .position(|&byte| byte != 0)
        .unwrap_or(bytes.len().saturating_sub(1));
    let mut text = String::with_capacity((bytes.len() - start) * 2);
    for byte in &bytes[start..] {
        let _ = write!(text, "{byte:02X}");
    }
    text
}

/// Return the SHA-256 digest of `der` as uppercase hex pairs joined with `:`.
fn fingerprint(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    let mut text = String::with_capacity(digest.len() * 3);
    for (index, byte) in digest.iter().enumerate() {
        if index > 0 {
            text.push(':');
        }
        let _ = write!(text, "{byte:02X}");
    }
    text
}

/// Return an X.509 time as seconds since the Unix epoch.
fn unix_time(time: x509_cert::time::Time) -> UnixTime {
    UnixTime(i64::try_from(time.to_unix_duration().as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect::time::CERTIFICATE_SOON;

    /// Return the bytes of a file in `tests/fixtures/inspect`.
    macro_rules! fixture {
        ($name:literal) => {
            include_bytes!(concat!("../../tests/fixtures/inspect/", $name)).as_slice()
        };
    }

    /// 2026-01-01T00:00:00Z, the start of the client certificates.
    const CLIENT_START: UnixTime = UnixTime(1_767_225_600);
    /// 2031-01-01T00:00:00Z, the end of the client certificates.
    const CLIENT_END: UnixTime = UnixTime(1_924_992_000);
    /// 2027-01-01T00:00:00Z, inside the validity of every fixture except `expired.pem`.
    const INSIDE: UnixTime = UnixTime(1_798_761_600);
    const DAY: i64 = 24 * 60 * 60;

    fn only(input: &[u8]) -> CertificateInfo {
        let mut read = read_certificates(input).unwrap();
        assert_eq!(read.certificates.len(), 1);
        read.certificates.remove(0)
    }

    /// Return the fingerprint that `openssl x509 -fingerprint -sha256` wrote into `text`.
    fn openssl_fingerprint(text: &[u8]) -> String {
        let text = std::str::from_utf8(text).unwrap();
        let (_, value) = text.trim().split_once('=').unwrap();
        value.to_owned()
    }

    fn data_text() -> &'static str {
        std::str::from_utf8(fixture!("ca.data.txt")).unwrap()
    }

    #[test]
    fn a_bundle_with_comments_gives_its_certificates_in_order() {
        let read = read_certificates(fixture!("bundle.pem")).unwrap();
        let names: Vec<_> = read
            .certificates
            .iter()
            .map(|certificate| certificate.common_name.as_deref().unwrap())
            .collect();
        assert_eq!(
            names,
            ["Fictional Example CA", "api.example.test", "old-user"]
        );
        assert_eq!(read.skipped_blocks, 0);
    }

    #[test]
    fn the_last_of_several_common_names_is_the_user_name() {
        let certificate = only(fixture!("multi-cn.pem"));
        assert_eq!(certificate.common_name.as_deref(), Some("second"));
        assert_eq!(certificate.subject, "O=dev,CN=second,CN=first");
    }

    #[test]
    fn a_client_certificate_gives_the_kubernetes_user_and_groups() {
        let certificate = only(fixture!("client-rsa.pem"));
        assert_eq!(certificate.common_name.as_deref(), Some("jane"));
        assert_eq!(certificate.organizations, ["dev", "ops"]);
        assert_eq!(certificate.subject, "CN=jane,O=ops,O=dev");
        assert_eq!(
            certificate.issuer,
            "CN=Fictional Example CA,O=Fictional Example"
        );
    }

    #[test]
    fn alternative_names_keep_their_kind_and_order() {
        let certificate = only(fixture!("client-rsa.pem"));
        assert_eq!(
            certificate.alt_names,
            [
                AltName::Dns("jane.example.test".to_owned()),
                AltName::Ip("192.0.2.10".parse().unwrap()),
                AltName::Ip("2001:db8::10".parse().unwrap()),
                AltName::Email("jane@example.test".to_owned()),
                AltName::Uri("spiffe://example.test/jane".to_owned()),
            ]
        );
    }

    #[test]
    fn a_client_certificate_gives_its_key_facts() {
        let certificate = only(fixture!("client-rsa.pem"));
        assert_eq!(certificate.serial_number, "0A1B2C3D4E5F");
        assert_eq!(
            certificate.key_usage,
            [KeyUsage::DigitalSignature, KeyUsage::KeyEncipherment]
        );
        assert_eq!(
            certificate.extended_key_usage,
            [ExtendedKeyUsage::ClientAuth]
        );
        assert_eq!(certificate.public_key, PublicKeyType::Rsa { bits: 2048 });
        assert_eq!(certificate.not_before, CLIENT_START);
        assert_eq!(certificate.not_after, CLIENT_END);
    }

    #[test]
    fn other_extended_key_usages_are_dotted_oids() {
        let certificate = only(fixture!("server.pem"));
        assert_eq!(
            certificate.extended_key_usage,
            [
                ExtendedKeyUsage::ServerAuth,
                ExtendedKeyUsage::ClientAuth,
                ExtendedKeyUsage::Other("1.3.6.1.5.5.7.3.4".to_owned()),
            ]
        );
        assert_eq!(certificate.serial_number, "5E");
    }

    #[test]
    fn every_key_usage_has_its_own_name() {
        assert_eq!(
            only(fixture!("usages-a.pem")).key_usage,
            [
                KeyUsage::ContentCommitment,
                KeyUsage::DataEncipherment,
                KeyUsage::DecipherOnly
            ]
        );
        assert_eq!(
            only(fixture!("usages-b.pem")).key_usage,
            [KeyUsage::KeyAgreement, KeyUsage::EncipherOnly]
        );
    }

    #[test]
    fn a_serial_number_with_a_sign_byte_is_written_as_openssl_writes_it() {
        let text = std::str::from_utf8(fixture!("sign-byte.serial")).unwrap();
        let (_, expected) = text.trim().split_once('=').unwrap();
        assert_eq!(only(fixture!("sign-byte.pem")).serial_number, expected);
    }

    #[test]
    fn the_serial_text_drops_leading_zero_bytes_and_keeps_one_zero() {
        assert_eq!(serial_hex(&[0x00, 0x80, 0xAB]), "80AB");
        assert_eq!(serial_hex(&[0x00, 0x00, 0x01]), "01");
        assert_eq!(serial_hex(&[0x00]), "00");
        assert_eq!(serial_hex(&[0x7F, 0x00]), "7F00");
    }

    #[test]
    fn a_ca_certificate_gives_its_key_usages() {
        let certificate = only(fixture!("ca.pem"));
        assert_eq!(
            certificate.key_usage,
            [KeyUsage::KeyCertSign, KeyUsage::CrlSign]
        );
        assert!(certificate.extended_key_usage.is_empty());
        assert!(certificate.alt_names.is_empty());
    }

    #[test]
    fn public_key_types_name_the_curve() {
        let key = |input| only(input).public_key;
        assert_eq!(
            key(fixture!("client-p256.pem")),
            PublicKeyType::Ecdsa { curve: Curve::P256 }
        );
        assert_eq!(
            key(fixture!("client-p384.pem")),
            PublicKeyType::Ecdsa { curve: Curve::P384 }
        );
        assert_eq!(
            key(fixture!("client-p521.pem")),
            PublicKeyType::Ecdsa { curve: Curve::P521 }
        );
        assert_eq!(key(fixture!("client-ed25519.pem")), PublicKeyType::Ed25519);
    }

    #[test]
    fn fingerprints_equal_the_openssl_output() {
        let pairs = [
            (fixture!("ca.pem"), fixture!("ca.fingerprint")),
            (
                fixture!("client-rsa.pem"),
                fixture!("client-rsa.fingerprint"),
            ),
            (
                fixture!("client-p256.pem"),
                fixture!("client-p256.fingerprint"),
            ),
            (
                fixture!("client-p384.pem"),
                fixture!("client-p384.fingerprint"),
            ),
            (
                fixture!("client-p521.pem"),
                fixture!("client-p521.fingerprint"),
            ),
            (
                fixture!("client-ed25519.pem"),
                fixture!("client-ed25519.fingerprint"),
            ),
            (fixture!("server.pem"), fixture!("server.fingerprint")),
            (fixture!("expired.pem"), fixture!("expired.fingerprint")),
        ];
        for (certificate, expected) in pairs {
            assert_eq!(
                only(certificate).fingerprint_sha256,
                openssl_fingerprint(expected)
            );
        }
    }

    #[test]
    fn a_der_certificate_reads_like_its_pem_form() {
        assert_eq!(
            only(fixture!("client-rsa.der")),
            only(fixture!("client-rsa.pem"))
        );
    }

    #[test]
    fn a_data_field_value_gives_its_certificate() {
        let inspection = inspect_data_field(data_text(), INSIDE, CERTIFICATE_SOON).unwrap();
        assert_eq!(inspection.certificates.len(), 1);
        assert_eq!(
            inspection.certificates[0].certificate,
            only(fixture!("ca.pem"))
        );
    }

    #[test]
    fn a_data_field_value_over_several_lines_gives_the_same_result() {
        let wrapped: String = data_text()
            .as_bytes()
            .chunks(76)
            .map(|line| format!("{}\r\n", std::str::from_utf8(line).unwrap()))
            .collect();
        assert_eq!(
            inspect_data_field(&wrapped, INSIDE, CERTIFICATE_SOON),
            inspect_data_field(data_text(), INSIDE, CERTIFICATE_SOON)
        );
    }

    #[test]
    fn a_data_field_value_that_kubectl_refuses_is_refused() {
        let text = data_text();
        let refused = |value: &str| inspect_data_field(value, INSIDE, CERTIFICATE_SOON);
        assert_eq!(
            refused(text.trim_end_matches('=')),
            Err(CertificateError::DataField(Base64Error::Padding))
        );
        assert_eq!(
            refused(&format!("{} {}", &text[..8], &text[8..])),
            Err(CertificateError::DataField(Base64Error::Character {
                offset: 8
            }))
        );
        assert_eq!(
            refused(&format!("-{}", &text[1..])),
            Err(CertificateError::DataField(Base64Error::Character {
                offset: 0
            }))
        );
    }

    #[test]
    fn the_status_follows_the_passed_time() {
        let certificate = only(fixture!("client-rsa.pem"));
        let at = |now| validity(&certificate, now, CERTIFICATE_SOON);
        assert_eq!(at(UnixTime(CLIENT_START.0 - 1)), Validity::NotYetValid);
        assert_eq!(at(INSIDE), Validity::Valid);
        assert_eq!(at(UnixTime(CLIENT_END.0 - 10 * DAY)), Validity::ExpiresSoon);
        assert_eq!(at(CLIENT_END), Validity::ExpiresSoon);
        assert_eq!(at(UnixTime(CLIENT_END.0 + 1)), Validity::Expired);
    }

    #[test]
    fn the_remaining_time_is_negative_after_the_end() {
        let remaining = |now| {
            inspect(fixture!("client-rsa.pem"), now, CERTIFICATE_SOON)
                .unwrap()
                .certificates[0]
                .remaining_seconds
        };
        assert_eq!(remaining(UnixTime(CLIENT_END.0 - DAY)), DAY);
        assert_eq!(remaining(UnixTime(CLIENT_END.0 + 60)), -60);
    }

    #[test]
    fn an_expired_certificate_in_a_bundle_sets_the_flag() {
        let inspection = inspect(fixture!("bundle.pem"), INSIDE, CERTIFICATE_SOON).unwrap();
        let statuses: Vec<_> = inspection
            .certificates
            .iter()
            .map(|status| status.validity)
            .collect();
        assert_eq!(
            statuses,
            [Validity::Valid, Validity::Valid, Validity::Expired]
        );
        assert!(inspection.any_expired);
    }

    #[test]
    fn valid_certificates_do_not_set_the_flag() {
        let inspection = inspect(fixture!("client-rsa.pem"), INSIDE, CERTIFICATE_SOON).unwrap();
        assert!(!inspection.any_expired);
    }

    #[test]
    fn a_private_key_alone_is_input_without_a_certificate() {
        assert_eq!(
            read_certificates(fixture!("client-rsa.pkcs8.key")),
            Err(CertificateError::NoCertificate { skipped_blocks: 1 })
        );
    }

    #[test]
    fn text_without_blocks_is_input_without_a_certificate() {
        let none = Err(CertificateError::NoCertificate { skipped_blocks: 0 });
        assert_eq!(read_certificates(b"not a certificate"), none);
        assert_eq!(read_certificates(b""), none);
    }

    #[test]
    fn other_blocks_and_blocks_with_headers_are_skipped_and_counted() {
        let mut input =
            b"-----BEGIN CERTIFICATE-----\nNote: header\n\nQUJD\n-----END CERTIFICATE-----\n"
                .to_vec();
        input.extend_from_slice(fixture!("client-p256.pkcs8.key"));
        input.extend_from_slice(fixture!("client-p256.pem"));
        let read = read_certificates(&input).unwrap();
        assert_eq!(read.certificates.len(), 1);
        assert_eq!(read.skipped_blocks, 2);
    }

    #[test]
    fn a_block_that_is_not_a_certificate_is_an_error_with_its_line() {
        let mut input = fixture!("ca.pem").to_vec();
        let begin_line = input.iter().filter(|&&byte| byte == b'\n').count() + 1;
        input.extend_from_slice(
            b"-----BEGIN CERTIFICATE-----\nc2VjcmV0LXZhbHVl\n-----END CERTIFICATE-----\n",
        );
        assert_eq!(
            read_certificates(&input),
            Err(CertificateError::Unreadable {
                line: Some(begin_line)
            })
        );
    }

    #[test]
    fn a_block_with_bad_base64_is_an_error_with_its_line() {
        let input = b"# comment\n-----BEGIN CERTIFICATE-----\nQU*D\n-----END CERTIFICATE-----\n";
        assert_eq!(
            read_certificates(input),
            Err(CertificateError::BlockEncoding {
                line: 2,
                error: Base64Error::Character { offset: 2 }
            })
        );
    }

    #[test]
    fn der_input_that_does_not_parse_is_an_error_without_a_line() {
        assert_eq!(
            read_certificates(b"\x30\x03\x02\x01\x01"),
            Err(CertificateError::Unreadable { line: None })
        );
    }

    #[test]
    fn results_hold_no_input_text() {
        let input = fixture!("bundle.pem");
        let printed = format!("{:?}", inspect(input, INSIDE, CERTIFICATE_SOON).unwrap());
        let body_lines = std::str::from_utf8(input)
            .unwrap()
            .lines()
            .filter(|line| line.len() == 64);
        for line in body_lines {
            assert!(!printed.contains(line));
        }
    }

    #[test]
    fn errors_hold_no_input_text() {
        let error = read_certificates(
            b"-----BEGIN CERTIFICATE-----\nc2VjcmV0LXZhbHVl\n-----END CERTIFICATE-----\n",
        )
        .unwrap_err();
        let printed = format!("{error} {error:?}");
        assert!(!printed.contains("c2VjcmV0LXZhbHVl"));
        assert_eq!(
            error.to_string(),
            "the certificate block at line 1 is not a valid certificate"
        );
    }
}
