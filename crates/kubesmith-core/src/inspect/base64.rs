//! Base64 decoding with the rules of `kubectl` and of JWT.
//!
//! The decoders keep the decoded bytes in buffers that are wiped on drop, because the bytes can be
//! a private key or a token. An error holds no part of the text.

use std::fmt;

use ::base64::Engine as _;
use ::base64::alphabet;
use ::base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use zeroize::Zeroizing;

/// The engine for `*-data` fields and PEM bodies: standard alphabet, padding required.
///
/// Go `encoding/base64.StdEncoding` accepts non-zero trailing bits, so this engine does too.
const STANDARD: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireCanonical)
        .with_decode_allow_trailing_bits(true),
);

/// The engine for JWT parts: URL alphabet, padding optional, trailing bits allowed.
const URL: GeneralPurpose = GeneralPurpose::new(
    &alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// The reason why base64 text does not decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base64Error {
    /// The padding is missing or wrong.
    Padding,
    /// The byte at `offset` is not part of the alphabet or is in the wrong place.
    Character {
        /// The byte offset in the input text, starting at 0.
        offset: usize,
    },
    /// The number of base64 characters cannot encode whole bytes.
    Length,
}

impl fmt::Display for Base64Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Padding => formatter.write_str("the base64 text has missing or wrong padding"),
            Self::Character { offset } => write!(
                formatter,
                "the base64 text has an invalid character at byte {offset}"
            ),
            Self::Length => formatter.write_str("the base64 text has a wrong length"),
        }
    }
}

impl std::error::Error for Base64Error {}

/// Decode the text of a `*-data` field as `kubectl` v1.36.1 does.
///
/// The rules are those of Go `base64.StdEncoding`: the standard alphabet, padding required,
/// CR and LF ignored, every other character outside the alphabet refused, and non-zero trailing
/// bits accepted.
pub fn decode_data_field(text: &str) -> Result<Zeroizing<Vec<u8>>, Base64Error> {
    decode_skipping(&STANDARD, text.as_bytes(), |byte| {
        byte == b'\r' || byte == b'\n'
    })
}

/// Decode one part of a JWT: the URL alphabet, padding optional, non-zero trailing bits accepted.
pub fn decode_token_part(text: &str) -> Result<Zeroizing<Vec<u8>>, Base64Error> {
    decode_skipping(&URL, text.as_bytes(), |_| false)
}

/// Decode the body of a PEM block as Go `encoding/pem` does: the rules of
/// [`decode_data_field`], and spaces and tabs are also ignored.
pub(crate) fn decode_pem_body(body: &[u8]) -> Result<Zeroizing<Vec<u8>>, Base64Error> {
    decode_skipping(&STANDARD, body, |byte| {
        matches!(byte, b'\r' | b'\n' | b' ' | b'\t')
    })
}

/// Decode `text` with `engine` after the removal of each byte for which `skip` is true.
fn decode_skipping(
    engine: &GeneralPurpose,
    text: &[u8],
    skip: impl Fn(u8) -> bool,
) -> Result<Zeroizing<Vec<u8>>, Base64Error> {
    if !text.iter().any(|&byte| skip(byte)) {
        return decode_with(engine, text, |offset| offset);
    }
    let kept: Zeroizing<Vec<u8>> =
        Zeroizing::new(text.iter().copied().filter(|&byte| !skip(byte)).collect());
    decode_with(engine, &kept, |offset| original_offset(text, &skip, offset))
}

/// Decode `text` with `engine`. `to_input` maps an offset in `text` to an offset in the input.
fn decode_with(
    engine: &GeneralPurpose,
    text: &[u8],
    to_input: impl Fn(usize) -> usize,
) -> Result<Zeroizing<Vec<u8>>, Base64Error> {
    engine
        .decode(text)
        .map(Zeroizing::new)
        .map_err(|error| match error {
            ::base64::DecodeError::InvalidByte(offset, _)
            | ::base64::DecodeError::InvalidLastSymbol { offset, .. } => Base64Error::Character {
                offset: to_input(offset),
            },
            ::base64::DecodeError::InvalidLength(_) => Base64Error::Length,
            ::base64::DecodeError::InvalidPadding => Base64Error::Padding,
        })
}

/// Return the offset in `text` of the kept byte number `kept_offset`.
fn original_offset(text: &[u8], skip: impl Fn(u8) -> bool, kept_offset: usize) -> usize {
    text.iter()
        .enumerate()
        .filter(|&(_, &byte)| !skip(byte))
        .nth(kept_offset)
        .map_or(text.len(), |(offset, _)| offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `<redacted>` in base64. The last character has non-zero trailing bits in the variant below.
    const VALUE: &str = "PHJlZGFjdGVkPg==";

    #[test]
    fn a_padded_value_decodes() {
        assert_eq!(decode_data_field(VALUE).unwrap().as_slice(), b"<redacted>");
    }

    #[test]
    fn line_breaks_give_the_same_bytes_as_one_line() {
        let split = "PHJl\nZGFj\r\ndGVk\nPg==\n";
        assert_eq!(
            decode_data_field(split).unwrap(),
            decode_data_field(VALUE).unwrap()
        );
    }

    #[test]
    fn non_zero_trailing_bits_are_accepted() {
        assert_eq!(
            decode_data_field("PHJlZGFjdGVkPh==").unwrap().as_slice(),
            b"<redacted>"
        );
    }

    #[test]
    fn missing_padding_is_refused() {
        assert_eq!(
            decode_data_field("PHJlZGFjdGVkPg"),
            Err(Base64Error::Padding)
        );
    }

    #[test]
    fn a_space_is_refused_at_its_offset() {
        assert_eq!(
            decode_data_field("PHJl ZGFjdGVkPg=="),
            Err(Base64Error::Character { offset: 4 })
        );
    }

    #[test]
    fn the_offset_counts_the_skipped_line_breaks() {
        assert_eq!(
            decode_data_field("PHJl\r\nZGFj\n*GVkPg=="),
            Err(Base64Error::Character { offset: 11 })
        );
    }

    #[test]
    fn the_url_alphabet_is_refused() {
        assert_eq!(
            decode_data_field("-_-_"),
            Err(Base64Error::Character { offset: 0 })
        );
    }

    #[test]
    fn a_lone_character_is_a_length_error() {
        assert_eq!(decode_data_field("QUJDR"), Err(Base64Error::Length));
    }

    #[test]
    fn empty_text_is_empty_bytes() {
        assert!(decode_data_field("").unwrap().is_empty());
        assert!(decode_data_field("\n").unwrap().is_empty());
    }

    #[test]
    fn an_error_text_holds_no_part_of_the_input() {
        let error = decode_data_field("c2VjcmV0 c2VjcmV0").unwrap_err();
        assert_eq!(
            error.to_string(),
            "the base64 text has an invalid character at byte 8"
        );
        assert_eq!(format!("{error:?}"), "Character { offset: 8 }");
    }

    #[test]
    fn token_parts_use_the_url_alphabet_without_padding() {
        assert_eq!(decode_token_part("-_8").unwrap().as_slice(), [0xfb, 0xff]);
        assert_eq!(decode_token_part("-_8=").unwrap().as_slice(), [0xfb, 0xff]);
        assert_eq!(
            decode_token_part("+/8"),
            Err(Base64Error::Character { offset: 0 })
        );
    }

    #[test]
    fn token_parts_do_not_skip_line_breaks() {
        assert_eq!(
            decode_token_part("e30\n"),
            Err(Base64Error::Character { offset: 3 })
        );
    }

    #[test]
    fn pem_bodies_also_skip_spaces_and_tabs() {
        assert_eq!(
            decode_pem_body(b" PHJl\tZGFj\r\n dGVkPg==  \n")
                .unwrap()
                .as_slice(),
            b"<redacted>"
        );
    }
}
