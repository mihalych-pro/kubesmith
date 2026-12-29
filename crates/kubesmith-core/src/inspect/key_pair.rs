//! The certificate and key pair check, with the input rules of Go `tls.X509KeyPair`.
//!
//! The check derives the public key from the private key and compares it with the public key of
//! the first certificate. Decoded key bytes stay in buffers that are wiped on drop. No result
//! holds key material.

use const_oid::ObjectIdentifier;
use const_oid::db::{rfc5912, rfc8410};
use der::Decode as _;
use der::asn1::{OctetStringRef, UintRef};
use pkcs1::{RsaPrivateKey, RsaPublicKey};
use pkcs8::PrivateKeyInfoRef;
use sec1::EcPrivateKey;
use x509_cert::spki::SubjectPublicKeyInfoOwned;
use zeroize::Zeroize as _;

use super::certificate::{CertificateError, Curve, curve_of, first_public_key};
use super::pem;

/// The PEM label of a PKCS#8 key and the end of the labels of the other key forms.
const PRIVATE_KEY_LABEL: &str = "PRIVATE KEY";
/// The PEM label of an encrypted PKCS#8 key.
const ENCRYPTED_KEY_LABEL: &str = "ENCRYPTED PRIVATE KEY";

/// The result of a pair check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairCheck {
    /// The private key belongs to the certificate.
    Match,
    /// The private key does not belong to the certificate, or the key types differ.
    Mismatch,
    /// The check cannot give a result.
    CannotCheck {
        /// The input that the check cannot use.
        input: PairInput,
        /// The reason.
        reason: CannotCheckReason,
    },
}

/// An input of the pair check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairInput {
    /// The client certificate input.
    Certificate,
    /// The private key input.
    Key,
}

/// The reason why the pair check cannot give a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CannotCheckReason {
    /// The input holds no certificate, or no PEM block of a private key.
    NotFound,
    /// The input does not parse.
    Unreadable,
    /// The private key is encrypted.
    Encrypted,
    /// The key type or the curve is not supported by the check.
    Unsupported,
}

/// Check whether the private key of `key_input` belongs to the first certificate of `cert_input`.
///
/// `cert_input` is PEM text or one DER certificate. The certificate is the first `CERTIFICATE`
/// block, also when the block has headers. `key_input` is PEM text. The key is the first block
/// whose label is `PRIVATE KEY` or ends with ` PRIVATE KEY`, in PKCS#8, PKCS#1 or SEC1 form
/// (tried in this order, as Go does).
///
/// The check supports RSA, ECDSA P-256 and P-384, and Ed25519 keys. A key of another type or
/// curve gives a mismatch when the certificate key has a different type or curve, and
/// [`CannotCheckReason::Unsupported`] when it has the same one.
pub fn check(cert_input: &[u8], key_input: &[u8]) -> PairCheck {
    let public_key = match first_public_key(cert_input) {
        Ok(public_key) => public_key,
        Err(error) => return cannot_check(PairInput::Certificate, certificate_reason(error)),
    };
    let derived = match derive_public_key(key_input) {
        Ok(derived) => derived,
        Err(reason) => return cannot_check(PairInput::Key, reason),
    };
    derived.compare(&public_key)
}

/// Check that `key_input` holds a readable, unencrypted private key, with the input rules of
/// [`check`].
///
/// A key of a type or curve that [`check`] does not support counts as readable.
///
/// # Errors
///
/// Returns the reason when the input has no private key block, the key is encrypted, or the
/// key does not parse.
pub fn read_key(key_input: &[u8]) -> Result<(), CannotCheckReason> {
    derive_public_key(key_input).map(|_| ())
}

/// Return the "cannot check" result for `input` and `reason`.
fn cannot_check(input: PairInput, reason: CannotCheckReason) -> PairCheck {
    PairCheck::CannotCheck { input, reason }
}

/// Return the reason for a certificate input that gives no public key.
fn certificate_reason(error: CertificateError) -> CannotCheckReason {
    match error {
        CertificateError::NoCertificate { .. } => CannotCheckReason::NotFound,
        _ => CannotCheckReason::Unreadable,
    }
}

/// A public key derived from a private key.
enum DerivedKey {
    Rsa {
        modulus: Vec<u8>,
        exponent: Vec<u8>,
    },
    P256(p256::PublicKey),
    P384(p384::PublicKey),
    Ed25519([u8; 32]),
    /// A key that the check cannot derive, with its algorithm OID and its curve OID.
    Unsupported {
        algorithm: ObjectIdentifier,
        curve: Option<ObjectIdentifier>,
    },
}

impl DerivedKey {
    /// Return the result of the comparison of this key with `certificate_key`.
    fn compare(&self, certificate_key: &SubjectPublicKeyInfoOwned) -> PairCheck {
        if let Self::Unsupported { algorithm, curve } = self {
            let same_type = certificate_key.algorithm.oid == *algorithm
                && (curve.is_none() || certificate_curve_oid(certificate_key) == *curve);
            return if same_type {
                cannot_check(PairInput::Key, CannotCheckReason::Unsupported)
            } else {
                PairCheck::Mismatch
            };
        }
        match self.matches(certificate_key) {
            Ok(true) => PairCheck::Match,
            Ok(false) => PairCheck::Mismatch,
            Err(reason) => cannot_check(PairInput::Certificate, reason),
        }
    }

    /// Return true when `certificate_key` holds this public key.
    ///
    /// A certificate key of another type or curve gives false. A certificate key of the same type
    /// that does not parse gives [`CannotCheckReason::Unreadable`].
    fn matches(
        &self,
        certificate_key: &SubjectPublicKeyInfoOwned,
    ) -> Result<bool, CannotCheckReason> {
        let algorithm = certificate_key.algorithm.oid;
        let bytes = certificate_key.subject_public_key.raw_bytes();
        match self {
            Self::Rsa { modulus, exponent } => {
                if algorithm != rfc5912::RSA_ENCRYPTION {
                    return Ok(false);
                }
                let key = RsaPublicKey::<UintRef<'_>>::from_der(bytes)
                    .map_err(|_| CannotCheckReason::Unreadable)?;
                Ok(key.modulus.as_bytes() == modulus.as_slice()
                    && key.public_exponent.as_bytes() == exponent.as_slice())
            }
            Self::P256(derived) => {
                if certificate_curve(certificate_key) != Some(Curve::P256) {
                    return Ok(false);
                }
                let key = p256::PublicKey::from_sec1_bytes(bytes)
                    .map_err(|_| CannotCheckReason::Unreadable)?;
                Ok(&key == derived)
            }
            Self::P384(derived) => {
                if certificate_curve(certificate_key) != Some(Curve::P384) {
                    return Ok(false);
                }
                let key = p384::PublicKey::from_sec1_bytes(bytes)
                    .map_err(|_| CannotCheckReason::Unreadable)?;
                Ok(&key == derived)
            }
            Self::Ed25519(derived) => Ok(algorithm == rfc8410::ID_ED_25519 && bytes == derived),
            Self::Unsupported { .. } => Ok(false),
        }
    }
}

/// Return the curve of an EC certificate key, or `None` for another key type.
fn certificate_curve(certificate_key: &SubjectPublicKeyInfoOwned) -> Option<Curve> {
    (certificate_key.algorithm.oid == rfc5912::ID_EC_PUBLIC_KEY)
        .then(|| curve_of(certificate_curve_oid(certificate_key)))
}

/// Return the OID in the algorithm parameters of a certificate key, which names the curve of an
/// EC key.
fn certificate_curve_oid(certificate_key: &SubjectPublicKeyInfoOwned) -> Option<ObjectIdentifier> {
    certificate_key
        .algorithm
        .parameters
        .as_ref()
        .and_then(|parameters| parameters.decode_as::<ObjectIdentifier>().ok())
}

/// Find the private key block of `key_input` and derive its public key.
fn derive_public_key(key_input: &[u8]) -> Result<DerivedKey, CannotCheckReason> {
    let block = pem::blocks(key_input)
        .into_iter()
        .find(|block| is_private_key_label(block.label()))
        .ok_or(CannotCheckReason::NotFound)?;
    if block.label() == ENCRYPTED_KEY_LABEL || block.is_encrypted() {
        return Err(CannotCheckReason::Encrypted);
    }
    let der = block.decode().map_err(|_| CannotCheckReason::Unreadable)?;
    if let Ok(info) = PrivateKeyInfoRef::from_der(&der) {
        return pkcs8_public_key(&info);
    }
    if let Ok(key) = RsaPrivateKey::<UintRef<'_>>::from_der(&der) {
        return Ok(rsa_public_key(&key));
    }
    if let Ok(key) = EcPrivateKey::from_der(&der) {
        return ec_public_key(&key, None);
    }
    Err(CannotCheckReason::Unreadable)
}

/// Return true for the label `PRIVATE KEY` and for labels that end with ` PRIVATE KEY`.
fn is_private_key_label(label: &str) -> bool {
    label == PRIVATE_KEY_LABEL
        || label
            .strip_suffix(PRIVATE_KEY_LABEL)
            .is_some_and(|prefix| prefix.ends_with(' '))
}

/// Derive the public key of a PKCS#8 key.
fn pkcs8_public_key(info: &PrivateKeyInfoRef<'_>) -> Result<DerivedKey, CannotCheckReason> {
    let private_key = info.private_key.as_bytes();
    match info.algorithm.oid {
        rfc5912::RSA_ENCRYPTION => RsaPrivateKey::<UintRef<'_>>::from_der(private_key)
            .map(|key| rsa_public_key(&key))
            .map_err(|_| CannotCheckReason::Unreadable),
        rfc5912::ID_EC_PUBLIC_KEY => {
            let curve = info
                .algorithm
                .parameters
                .and_then(|parameters| parameters.decode_as::<ObjectIdentifier>().ok());
            let key =
                EcPrivateKey::from_der(private_key).map_err(|_| CannotCheckReason::Unreadable)?;
            ec_public_key(&key, curve)
        }
        rfc8410::ID_ED_25519 => ed25519_public_key(private_key),
        other => Ok(DerivedKey::Unsupported {
            algorithm: other,
            curve: None,
        }),
    }
}

/// Return the public part of an RSA private key.
fn rsa_public_key(key: &RsaPrivateKey<UintRef<'_>>) -> DerivedKey {
    DerivedKey::Rsa {
        modulus: key.modulus.as_bytes().to_vec(),
        exponent: key.public_exponent.as_bytes().to_vec(),
    }
}

/// Derive the public point of a SEC1 key. The curve comes from the PKCS#8 algorithm parameters
/// (`outer_curve`) or else from the SEC1 parameters.
fn ec_public_key(
    key: &EcPrivateKey<'_>,
    outer_curve: Option<ObjectIdentifier>,
) -> Result<DerivedKey, CannotCheckReason> {
    let curve = outer_curve
        .or_else(|| {
            key.parameters
                .and_then(|parameters| parameters.named_curve())
        })
        .ok_or(CannotCheckReason::Unreadable)?;
    match curve_of(Some(curve)) {
        Curve::P256 => p256::SecretKey::from_slice(key.private_key)
            .map(|secret| DerivedKey::P256(secret.public_key()))
            .map_err(|_| CannotCheckReason::Unreadable),
        Curve::P384 => p384::SecretKey::from_slice(key.private_key)
            .map(|secret| DerivedKey::P384(secret.public_key()))
            .map_err(|_| CannotCheckReason::Unreadable),
        Curve::P521 | Curve::Other(_) => Ok(DerivedKey::Unsupported {
            algorithm: rfc5912::ID_EC_PUBLIC_KEY,
            curve: Some(curve),
        }),
    }
}

/// Derive the Ed25519 public key from the PKCS#8 private key field, which holds the 32-byte seed
/// as an `OCTET STRING` (RFC 8410 7).
fn ed25519_public_key(private_key: &[u8]) -> Result<DerivedKey, CannotCheckReason> {
    let seed =
        <&OctetStringRef>::from_der(private_key).map_err(|_| CannotCheckReason::Unreadable)?;
    let mut seed = ed25519_compact::Seed::from_slice(seed.as_bytes())
        .map_err(|_| CannotCheckReason::Unreadable)?;
    let pair = ed25519_compact::KeyPair::try_from_seed(seed);
    seed.zeroize();
    pair.map(|pair| DerivedKey::Ed25519(*pair.pk))
        .map_err(|_| CannotCheckReason::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Return the bytes of a file in `tests/fixtures/inspect`.
    macro_rules! fixture {
        ($name:literal) => {
            include_bytes!(concat!("../../tests/fixtures/inspect/", $name)).as_slice()
        };
    }

    fn key_problem(reason: CannotCheckReason) -> PairCheck {
        cannot_check(PairInput::Key, reason)
    }

    fn certificate_problem(reason: CannotCheckReason) -> PairCheck {
        cannot_check(PairInput::Certificate, reason)
    }

    #[test]
    fn matching_pairs_match() {
        let pairs = [
            (fixture!("client-rsa.pem"), fixture!("client-rsa.pkcs1.key")),
            (fixture!("client-rsa.pem"), fixture!("client-rsa.pkcs8.key")),
            (
                fixture!("client-p256.pem"),
                fixture!("client-p256.sec1.key"),
            ),
            (
                fixture!("client-p256.pem"),
                fixture!("client-p256.sec1-no-public.key"),
            ),
            (
                fixture!("client-p256.pem"),
                fixture!("client-p256.pkcs8.key"),
            ),
            (
                fixture!("client-p384.pem"),
                fixture!("client-p384.pkcs8.key"),
            ),
            (
                fixture!("client-ed25519.pem"),
                fixture!("client-ed25519.pkcs8.key"),
            ),
        ];
        for (certificate, key) in pairs {
            assert_eq!(check(certificate, key), PairCheck::Match);
        }
    }

    #[test]
    fn a_der_certificate_matches_its_key() {
        assert_eq!(
            check(fixture!("client-rsa.der"), fixture!("client-rsa.pkcs1.key")),
            PairCheck::Match
        );
    }

    #[test]
    fn the_key_of_another_certificate_is_a_mismatch() {
        let pairs = [
            (fixture!("client-rsa.pem"), fixture!("ca.key")),
            (fixture!("ca.pem"), fixture!("client-rsa.pkcs8.key")),
            (
                fixture!("client-p256.pem"),
                fixture!("other-p256.pkcs8.key"),
            ),
            (
                fixture!("client-p384.pem"),
                fixture!("other-p384.pkcs8.key"),
            ),
            (
                fixture!("client-ed25519.pem"),
                fixture!("other-ed25519.pkcs8.key"),
            ),
            (
                fixture!("client-p256.pem"),
                fixture!("client-p384.pkcs8.key"),
            ),
            (
                fixture!("client-p384.pem"),
                fixture!("client-p256.sec1.key"),
            ),
            (
                fixture!("client-rsa.pem"),
                fixture!("client-ed25519.pkcs8.key"),
            ),
            (
                fixture!("client-ed25519.pem"),
                fixture!("client-rsa.pkcs1.key"),
            ),
            (
                fixture!("client-p521.pem"),
                fixture!("client-p256.sec1.key"),
            ),
        ];
        for (certificate, key) in pairs {
            assert_eq!(check(certificate, key), PairCheck::Mismatch);
        }
    }

    #[test]
    fn the_first_certificate_of_a_chain_is_compared() {
        let mut chain = fixture!("client-rsa.pem").to_vec();
        chain.extend_from_slice(fixture!("ca.pem"));
        assert_eq!(
            check(&chain, fixture!("client-rsa.pkcs8.key")),
            PairCheck::Match
        );
        let mut reversed = fixture!("ca.pem").to_vec();
        reversed.extend_from_slice(fixture!("client-rsa.pem"));
        assert_eq!(
            check(&reversed, fixture!("client-rsa.pkcs8.key")),
            PairCheck::Mismatch
        );
    }

    #[test]
    fn a_leaf_block_with_headers_is_compared() {
        let leaf = std::str::from_utf8(fixture!("client-rsa.pem")).unwrap();
        let mut chain = leaf
            .replacen(
                "-----BEGIN CERTIFICATE-----\n",
                "-----BEGIN CERTIFICATE-----\nNote: leaf\n\n",
                1,
            )
            .into_bytes();
        chain.extend_from_slice(fixture!("ca.pem"));
        assert_eq!(
            check(&chain, fixture!("client-rsa.pkcs8.key")),
            PairCheck::Match
        );
    }

    #[test]
    fn the_key_block_is_found_after_other_blocks() {
        let mut combined = fixture!("client-p256.pem").to_vec();
        combined.extend_from_slice(b"comment\n");
        combined.extend_from_slice(fixture!("client-p256.sec1.key"));
        assert_eq!(check(&combined, &combined), PairCheck::Match);
    }

    #[test]
    fn the_first_key_block_is_used() {
        let mut keys = fixture!("ca.key").to_vec();
        keys.extend_from_slice(fixture!("client-rsa.pkcs8.key"));
        assert_eq!(
            check(fixture!("client-rsa.pem"), &keys),
            PairCheck::Mismatch
        );
    }

    #[test]
    fn encrypted_keys_cannot_be_checked() {
        let encrypted = key_problem(CannotCheckReason::Encrypted);
        let certificate = fixture!("client-rsa.pem");
        assert_eq!(
            check(certificate, fixture!("encrypted.pkcs8.key")),
            encrypted
        );
        assert_eq!(
            check(certificate, fixture!("encrypted.legacy.key")),
            encrypted
        );
    }

    #[test]
    fn a_p521_key_is_unsupported() {
        assert_eq!(
            check(
                fixture!("client-p521.pem"),
                fixture!("client-p521.pkcs8.key")
            ),
            key_problem(CannotCheckReason::Unsupported)
        );
    }

    #[test]
    fn an_unsupported_key_of_another_type_is_a_mismatch() {
        let pairs = [
            (
                fixture!("client-rsa.pem"),
                fixture!("client-p521.pkcs8.key"),
            ),
            (
                fixture!("client-p256.pem"),
                fixture!("client-p521.pkcs8.key"),
            ),
            (fixture!("client-rsa.pem"), fixture!("x25519.pkcs8.key")),
            (fixture!("client-ed25519.pem"), fixture!("x25519.pkcs8.key")),
            (
                fixture!("client-x25519.pem"),
                fixture!("client-p521.pkcs8.key"),
            ),
        ];
        for (certificate, key) in pairs {
            assert_eq!(check(certificate, key), PairCheck::Mismatch);
        }
    }

    #[test]
    fn an_unsupported_key_of_the_certificate_type_cannot_be_checked() {
        assert_eq!(
            check(fixture!("client-x25519.pem"), fixture!("x25519.pkcs8.key")),
            key_problem(CannotCheckReason::Unsupported)
        );
    }

    #[test]
    fn a_key_input_without_a_key_block_names_the_key_input() {
        let not_found = key_problem(CannotCheckReason::NotFound);
        let certificate = fixture!("client-rsa.pem");
        assert_eq!(check(certificate, certificate), not_found);
        assert_eq!(check(certificate, b""), not_found);
        assert_eq!(
            check(
                certificate,
                b"-----BEGIN PUBLIC KEY-----\nQUJD\n-----END PUBLIC KEY-----\n"
            ),
            not_found
        );
    }

    #[test]
    fn a_key_block_that_does_not_parse_is_unreadable() {
        let unreadable = key_problem(CannotCheckReason::Unreadable);
        let certificate = fixture!("client-rsa.pem");
        assert_eq!(
            check(
                certificate,
                b"-----BEGIN PRIVATE KEY-----\nc2VjcmV0LXZhbHVl\n-----END PRIVATE KEY-----\n"
            ),
            unreadable
        );
        assert_eq!(
            check(
                certificate,
                b"-----BEGIN RSA PRIVATE KEY-----\nQU*D\n-----END RSA PRIVATE KEY-----\n"
            ),
            unreadable
        );
    }

    #[test]
    fn a_certificate_input_without_a_certificate_names_the_certificate_input() {
        let key = fixture!("client-rsa.pkcs8.key");
        assert_eq!(
            check(key, key),
            certificate_problem(CannotCheckReason::NotFound)
        );
        assert_eq!(
            check(
                b"-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n",
                key
            ),
            certificate_problem(CannotCheckReason::Unreadable)
        );
    }

    #[test]
    fn read_key_accepts_supported_and_unsupported_key_types() {
        assert_eq!(read_key(fixture!("client-rsa.pkcs1.key")), Ok(()));
        assert_eq!(read_key(fixture!("client-p256.sec1.key")), Ok(()));
        assert_eq!(read_key(fixture!("client-p521.pkcs8.key")), Ok(()));
    }

    #[test]
    fn read_key_names_what_it_cannot_read() {
        assert_eq!(
            read_key(fixture!("encrypted.pkcs8.key")),
            Err(CannotCheckReason::Encrypted)
        );
        assert_eq!(
            read_key(fixture!("encrypted.legacy.key")),
            Err(CannotCheckReason::Encrypted)
        );
        assert_eq!(
            read_key(fixture!("ca.pem")),
            Err(CannotCheckReason::NotFound)
        );
        let broken = b"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n";
        assert_eq!(read_key(broken), Err(CannotCheckReason::Unreadable));
    }

    #[test]
    fn private_key_labels_follow_go() {
        assert!(is_private_key_label("PRIVATE KEY"));
        assert!(is_private_key_label("RSA PRIVATE KEY"));
        assert!(is_private_key_label("EC PRIVATE KEY"));
        assert!(is_private_key_label("ENCRYPTED PRIVATE KEY"));
        assert!(!is_private_key_label("XPRIVATE KEY"));
        assert!(!is_private_key_label("PRIVATE KEYS"));
        assert!(!is_private_key_label("PUBLIC KEY"));
    }

    #[test]
    fn results_hold_no_key_text() {
        let key = fixture!("client-rsa.pkcs8.key");
        let results = [
            check(fixture!("client-rsa.pem"), key),
            check(fixture!("ca.pem"), key),
            check(fixture!("client-rsa.pem"), fixture!("encrypted.pkcs8.key")),
            check(b"", key),
        ];
        let printed = format!("{results:?}");
        let key_lines = std::str::from_utf8(key)
            .unwrap()
            .lines()
            .filter(|line| !line.starts_with("-----"));
        for line in key_lines {
            assert!(!printed.contains(line));
        }
    }
}
