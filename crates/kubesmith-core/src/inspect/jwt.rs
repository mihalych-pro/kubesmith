//! The JWT inspector. It decodes a compact JWS token on this machine and does not check the
//! signature.

use std::fmt;
use std::time::Duration;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;
use zeroize::Zeroizing;

use super::base64::{Base64Error, decode_token_part};
use super::claims::{self, ClaimText};
use super::time::{UnixTime, Validity};
use crate::i18n::Language;

/// The largest token in bytes that the inspector reads. Real tokens have a few kilobytes.
pub const MAX_TOKEN_LEN: usize = 64 * 1024;

/// The limit of the absolute size of a time claim in seconds, 2^62. A time claim at or above it
/// is not readable.
const TIME_CLAIM_LIMIT: f64 = 4_611_686_018_427_387_904.0;

/// The result of the signature check. The inspector never checks the signature, so the only
/// value is `NotVerified`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureCheck {
    /// The signature is not verified. The token can be forged.
    NotVerified,
}

/// The header fields that the inspector reports. A field that is missing or not a string is
/// `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TokenHeader {
    /// The signature algorithm, for example `RS256` or `none`.
    pub alg: Option<String>,
    /// The token type, for example `JWT`.
    pub typ: Option<String>,
    /// The ID of the key that signed the token.
    pub kid: Option<String>,
}

/// One claim of the payload with its JSON value.
#[derive(Clone, PartialEq)]
pub struct Claim {
    pub name: String,
    pub value: Value,
}

impl Claim {
    /// Return the title and the explanation of the claim in `language`. An unknown claim
    /// gives `None`.
    pub fn text(&self, language: Language) -> Option<ClaimText> {
        claims::claim_text(&self.name, language)
    }
}

impl fmt::Debug for Claim {
    /// Write the claim name and the kind of its value. The value itself stays hidden.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Claim")
            .field("name", &self.name)
            .field("value", &format_args!("{}", value_kind(&self.value)))
            .finish()
    }
}

/// A time claim (`exp`, `iat` or `nbf`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TimeClaim {
    /// The payload has no such claim.
    Absent,
    /// The claim is not a number, or the number is too large.
    Unreadable,
    /// The claim is a time.
    At {
        /// The time. A fractional value is cut to whole seconds.
        time: UnixTime,
        /// The signed distance from the passed time to `time` in seconds. A negative value
        /// means that `time` is before the passed time.
        offset_seconds: i64,
    },
}

impl TimeClaim {
    /// Return the time when the claim is readable.
    pub fn time(self) -> Option<UnixTime> {
        match self {
            TimeClaim::At { time, .. } => Some(time),
            TimeClaim::Absent | TimeClaim::Unreadable => None,
        }
    }
}

impl fmt::Debug for TimeClaim {
    /// Write the kind of the claim. The time itself stays hidden, because it is a claim value.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimeClaim::Absent => formatter.write_str("Absent"),
            TimeClaim::Unreadable => formatter.write_str("Unreadable"),
            TimeClaim::At { .. } => formatter.debug_struct("At").finish_non_exhaustive(),
        }
    }
}

/// The result of an inspection. It holds no part of the token text and no signature.
#[derive(Clone, PartialEq)]
pub struct TokenInspection {
    /// Always `SignatureCheck::NotVerified`.
    pub signature: SignatureCheck,
    pub header: TokenHeader,
    /// The payload claims in the order of the token. A repeated name stays repeated.
    pub claims: Vec<Claim>,
    /// The payload as formatted JSON. The top-level claims keep the order of the token.
    /// Nested objects are in key order.
    pub payload_json: String,
    /// The claim `exp`.
    pub expires: TimeClaim,
    /// The claim `iat`.
    pub issued_at: TimeClaim,
    /// The claim `nbf`.
    pub not_before: TimeClaim,
    /// The status of the token at the passed time.
    pub status: Validity,
}

impl fmt::Debug for TokenInspection {
    /// Write the header, the claim names and the times as kinds. Claim values stay hidden.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TokenInspection")
            .field("signature", &self.signature)
            .field("header", &self.header)
            .field("claims", &self.claims)
            .field("payload_json", &format_args!("<hidden>"))
            .field("expires", &self.expires)
            .field("issued_at", &self.issued_at)
            .field("not_before", &self.not_before)
            .field("status", &self.status)
            .finish()
    }
}

/// A part of a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenPart {
    Header,
    Payload,
    Signature,
}

impl fmt::Display for TokenPart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            TokenPart::Header => "header",
            TokenPart::Payload => "payload",
            TokenPart::Signature => "signature",
        })
    }
}

/// The error for input that is not a decodable JWS token. It holds no part of the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JwtError {
    /// The input is longer than `MAX_TOKEN_LEN` bytes.
    TooLong { length: usize },
    /// The input has five parts: an encrypted JWE token.
    Encrypted,
    /// The input does not have three parts.
    PartCount { found: usize },
    /// A part is not valid base64url. The offset of `problem` counts bytes from the start of
    /// the part.
    Base64 {
        part: TokenPart,
        problem: Base64Error,
    },
    /// The header or the payload is not valid JSON.
    InvalidJson { part: TokenPart },
    /// The header or the payload is valid JSON but not a JSON object.
    NotObject { part: TokenPart },
}

impl fmt::Display for JwtError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JwtError::TooLong { length } => write!(
                formatter,
                "the token has {length} bytes, more than the limit of {MAX_TOKEN_LEN}"
            ),
            JwtError::Encrypted => formatter.write_str(
                "the token is an encrypted JWE token with five parts; only signed tokens decode",
            ),
            JwtError::PartCount { found } => write!(
                formatter,
                "the token has {found} parts separated by '.', expected 3"
            ),
            JwtError::Base64 { part, problem } => {
                write!(
                    formatter,
                    "the {part} of the token does not decode: {problem}"
                )
            }
            JwtError::InvalidJson { part } => write!(formatter, "the {part} is not valid JSON"),
            JwtError::NotObject { part } => write!(formatter, "the {part} is not a JSON object"),
        }
    }
}

impl std::error::Error for JwtError {}

/// Decode `token` and compute its status at `now` with the "expires soon" window `soon`.
///
/// White space at both ends of `token` is ignored. The signature part must be base64url but
/// can be empty. The function does not check the signature.
pub fn inspect(token: &str, now: UnixTime, soon: Duration) -> Result<TokenInspection, JwtError> {
    let [header, payload, signature] = split(token)?;
    let header = decode_object(header, TokenPart::Header)?;
    let payload = decode_object(payload, TokenPart::Payload)?;
    decode_part(signature, TokenPart::Signature)?;

    let payload_json = payload.to_pretty_json();
    let claims: Vec<Claim> = payload
        .0
        .into_iter()
        .map(|(name, value)| Claim { name, value })
        .collect();
    let expires = time_claim(&claims, "exp", now);
    let issued_at = time_claim(&claims, "iat", now);
    let not_before = time_claim(&claims, "nbf", now);
    let status = Validity::at(now, soon, not_before.time(), expires.time());
    Ok(TokenInspection {
        signature: SignatureCheck::NotVerified,
        header: TokenHeader {
            alg: header.last_string("alg"),
            typ: header.last_string("typ"),
            kid: header.last_string("kid"),
        },
        claims,
        payload_json,
        expires,
        issued_at,
        not_before,
        status,
    })
}

/// Return `true` when `value` looks like a JWT: three base64url parts and a header that is a
/// JSON object with a string `alg`. The payload is not read as JSON.
pub fn looks_like_jwt(value: &str) -> bool {
    let Ok([header, payload, signature]) = split(value) else {
        return false;
    };
    decode_part(payload, TokenPart::Payload).is_ok()
        && decode_part(signature, TokenPart::Signature).is_ok()
        && decode_object(header, TokenPart::Header)
            .is_ok_and(|header| header.last_string("alg").is_some())
}

/// Split a token into its three parts after the size check.
fn split(token: &str) -> Result<[&str; 3], JwtError> {
    if token.len() > MAX_TOKEN_LEN {
        return Err(JwtError::TooLong {
            length: token.len(),
        });
    }
    let parts: Vec<&str> = token.trim().split('.').collect();
    match parts[..] {
        [header, payload, signature] => Ok([header, payload, signature]),
        [_, _, _, _, _] => Err(JwtError::Encrypted),
        _ => Err(JwtError::PartCount { found: parts.len() }),
    }
}

fn decode_part(text: &str, part: TokenPart) -> Result<Zeroizing<Vec<u8>>, JwtError> {
    decode_token_part(text).map_err(|problem| JwtError::Base64 { part, problem })
}

/// Decode a part and read it as a JSON object.
fn decode_object(text: &str, part: TokenPart) -> Result<OrderedObject, JwtError> {
    let bytes = decode_part(text, part)?;
    serde_json::from_slice(&bytes).map_err(|error| match error.classify() {
        // The members are `Value`, which accepts any JSON. A data error comes only from a
        // top-level value that is not an object.
        serde_json::error::Category::Data => JwtError::NotObject { part },
        _ => JwtError::InvalidJson { part },
    })
}

/// Return the time claim `name` at `now`. When the name repeats, the last value counts, as in
/// Go `encoding/json`.
fn time_claim(claims: &[Claim], name: &str, now: UnixTime) -> TimeClaim {
    let Some(claim) = claims.iter().rev().find(|claim| claim.name == name) else {
        return TimeClaim::Absent;
    };
    match numeric_date(&claim.value) {
        Some(time) => TimeClaim::At {
            time,
            offset_seconds: time.0.saturating_sub(now.0),
        },
        None => TimeClaim::Unreadable,
    }
}

/// Read a JSON number as whole seconds, as Go `go-jose` does: the number becomes a 64-bit
/// float, a float with an absolute size of 2^62 or more is not readable, and the fraction is
/// cut toward zero.
fn numeric_date(value: &Value) -> Option<UnixTime> {
    let real = value.as_f64()?;
    if real.abs() >= TIME_CLAIM_LIMIT {
        return None;
    }
    Some(UnixTime(real.trunc() as i64))
}

/// Return the name of the kind of a JSON value.
fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// A JSON object with its members in the order of the text.
struct OrderedObject(Vec<(String, Value)>);

impl OrderedObject {
    /// Return the last member `name` when it is a string.
    fn last_string(&self, name: &str) -> Option<String> {
        self.0
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .and_then(|(_, value)| value.as_str())
            .map(str::to_owned)
    }

    /// Return the object as formatted JSON with the members in their order.
    fn to_pretty_json(&self) -> String {
        // JSON values with string keys always serialize, so the error branch is not reached.
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

impl Serialize for OrderedObject {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for OrderedObject {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(OrderedObjectVisitor)
    }
}

/// Reads the members of a JSON object into a list in the order of the text.
struct OrderedObjectVisitor;

impl<'de> Visitor<'de> for OrderedObjectVisitor {
    type Value = OrderedObject;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<OrderedObject, A::Error> {
        let mut members = Vec::with_capacity(map.size_hint().unwrap_or(0));
        while let Some(member) = map.next_entry::<String, Value>()? {
            members.push(member);
        }
        Ok(OrderedObject(members))
    }
}

#[cfg(test)]
mod tests;
