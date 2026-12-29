//! The type that kubectl gives to a scalar.
//!
//! kubectl reads a kubeconfig with go-yaml v2 (`go.yaml.in/yaml/v2` v2.4.3,
//! `resolve.go` and `decode.go`) into untyped values and then decodes JSON.
//! This module copies the rules of `resolve` for a plain scalar and for a
//! scalar with a tag. A plain timestamp stays a string, because go-yaml v2
//! gives a string for a timestamp in an untyped value.

/// The type of a plain scalar as kubectl reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlainType {
    /// Null: the empty scalar, `~`, `null`, `Null` or `NULL`.
    Null,
    /// A boolean of the YAML 1.1 table of go-yaml v2.
    Bool(bool),
    /// An integer.
    Integer,
    /// A float, including `.inf` and `.nan`.
    Float,
    /// Any other text.
    String,
}

/// Return the core tag that `tag` names, or `None` for any other tag.
/// The tag is in its long form, for example `tag:yaml.org,2002:bool`.
fn core_tag(tag: &str) -> Option<&str> {
    tag.strip_prefix("tag:yaml.org,2002:")
}

/// The reason why go-yaml v2 refuses a scalar with a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TagError {
    /// The text does not have the type of the tag, for example `!!bool tRUE`.
    Mismatch,
    /// The tag is `!!binary` or `!!timestamp`. kubectl reads them, but
    /// `serde-saphyr` refuses `!!timestamp` and the model does not decode
    /// base64, so the model refuses both.
    Unsupported,
}

/// Return the type that kubectl gives to the scalar `text` with the tag
/// `tag` in its long form, for any scalar style.
///
/// A tag outside the core schema, such as a local tag `!foo`, gives a
/// string. `!!str` gives a string. `!!bool`, `!!int`, `!!float` and
/// `!!null` need text of that type; `!!float` also takes an integer.
pub(super) fn tagged_type(tag: &str, text: &str) -> Result<PlainType, TagError> {
    let wanted = match core_tag(tag) {
        Some("str") => return Ok(PlainType::String),
        Some("binary" | "timestamp") => return Err(TagError::Unsupported),
        Some(wanted @ ("bool" | "int" | "float" | "null")) => wanted,
        _ => return Ok(PlainType::String),
    };
    let found = plain_type(text);
    let matches = matches!(
        (wanted, found),
        ("bool", PlainType::Bool(_))
            | ("int", PlainType::Integer)
            | ("float", PlainType::Integer | PlainType::Float)
            | ("null", PlainType::Null)
    );
    if !matches {
        return Err(TagError::Mismatch);
    }
    Ok(match (wanted, found) {
        ("float", _) => PlainType::Float,
        (_, found) => found,
    })
}

/// Words with a fixed type, in the exact case variants of go-yaml v2.
const WORDS: &[(&str, PlainType)] = &[
    ("y", PlainType::Bool(true)),
    ("Y", PlainType::Bool(true)),
    ("yes", PlainType::Bool(true)),
    ("Yes", PlainType::Bool(true)),
    ("YES", PlainType::Bool(true)),
    ("true", PlainType::Bool(true)),
    ("True", PlainType::Bool(true)),
    ("TRUE", PlainType::Bool(true)),
    ("on", PlainType::Bool(true)),
    ("On", PlainType::Bool(true)),
    ("ON", PlainType::Bool(true)),
    ("n", PlainType::Bool(false)),
    ("N", PlainType::Bool(false)),
    ("no", PlainType::Bool(false)),
    ("No", PlainType::Bool(false)),
    ("NO", PlainType::Bool(false)),
    ("false", PlainType::Bool(false)),
    ("False", PlainType::Bool(false)),
    ("FALSE", PlainType::Bool(false)),
    ("off", PlainType::Bool(false)),
    ("Off", PlainType::Bool(false)),
    ("OFF", PlainType::Bool(false)),
    ("", PlainType::Null),
    ("~", PlainType::Null),
    ("null", PlainType::Null),
    ("Null", PlainType::Null),
    ("NULL", PlainType::Null),
    (".nan", PlainType::Float),
    (".NaN", PlainType::Float),
    (".NAN", PlainType::Float),
    (".inf", PlainType::Float),
    (".Inf", PlainType::Float),
    (".INF", PlainType::Float),
    ("+.inf", PlainType::Float),
    ("+.Inf", PlainType::Float),
    ("+.INF", PlainType::Float),
    ("-.inf", PlainType::Float),
    ("-.Inf", PlainType::Float),
    ("-.INF", PlainType::Float),
];

/// Return the type that kubectl gives to the plain scalar `text`.
pub(super) fn plain_type(text: &str) -> PlainType {
    if let Some((_, found)) = WORDS.iter().find(|(word, _)| *word == text) {
        return *found;
    }
    match text.as_bytes().first() {
        Some(b'.') if is_go_float(text) => PlainType::Float,
        Some(b'0'..=b'9' | b'+' | b'-') => number_after_hint(text),
        _ => PlainType::String,
    }
}

/// Return the type that go-yaml v2 gives to `text`, which starts with a
/// digit or a sign.
fn number_after_hint(text: &str) -> PlainType {
    // go-yaml removes every underscore before it parses a number.
    let plain = text.replace('_', "");
    if parse_int(&plain).is_ok() || parse_uint(&plain).is_ok() {
        return PlainType::Integer;
    }
    if is_yaml_style_float(&plain) && is_finite_float(&plain) {
        return PlainType::Float;
    }
    // go-yaml also tries `-0b` with the digits in base 2. `parse_int`
    // accepts every such value already, so that step has no case here.
    if let Some(digits) = plain.strip_prefix("0b")
        && parse_signed_digits(digits, 2).is_ok()
    {
        return PlainType::Integer;
    }
    PlainType::String
}

/// The reason why Go `strconv` refuses a number.
#[derive(Debug, PartialEq, Eq)]
enum NumberError {
    /// The text is not a number.
    Syntax,
    /// The number is outside the range of the target type.
    Range,
}

/// Parse `text` like Go `strconv.ParseInt(text, 0, 64)` on text without
/// underscores.
fn parse_int(text: &str) -> Result<(), NumberError> {
    let (negative, unsigned) = split_sign(text);
    let value = parse_uint(unsigned)?;
    let limit = 1_u64 << 63;
    if (!negative && value >= limit) || (negative && value > limit) {
        return Err(NumberError::Range);
    }
    Ok(())
}

/// Parse `text` like Go `strconv.ParseInt(text, base, 64)` for base 2.
fn parse_signed_digits(text: &str, base: u32) -> Result<(), NumberError> {
    let (negative, unsigned) = split_sign(text);
    let value = parse_digits(unsigned, base)?;
    let limit = 1_u64 << 63;
    if (!negative && value >= limit) || (negative && value > limit) {
        return Err(NumberError::Range);
    }
    Ok(())
}

/// Split one leading `+` or `-` from `text`. Return true for `-`.
fn split_sign(text: &str) -> (bool, &str) {
    if let Some(rest) = text.strip_prefix('-') {
        (true, rest)
    } else {
        (false, text.strip_prefix('+').unwrap_or(text))
    }
}

/// Parse `text` like Go `strconv.ParseUint(text, 0, 64)` on text without
/// underscores. A leading `0` selects base 8, and `0b`, `0o` or `0x` (in any
/// case) select base 2, 8 or 16 when at least one character follows.
fn parse_uint(text: &str) -> Result<u64, NumberError> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'0') {
        return parse_digits(text, 10);
    }
    if bytes.len() >= 3 {
        let base = match bytes[1].to_ascii_lowercase() {
            b'b' => Some(2),
            b'o' => Some(8),
            b'x' => Some(16),
            _ => None,
        };
        if let Some(base) = base {
            return parse_digits(&text[2..], base);
        }
    }
    // Go reads the rest after the `0` in base 8. The rest can be empty.
    let rest = &text[1..];
    if rest.is_empty() {
        return Ok(0);
    }
    parse_digits(rest, 8)
}

/// Parse the digits `text` in `base` into a `u64`. Empty text is a syntax error.
fn parse_digits(text: &str, base: u32) -> Result<u64, NumberError> {
    if text.is_empty() {
        return Err(NumberError::Syntax);
    }
    let mut value: u64 = 0;
    let mut overflow = false;
    for character in text.chars() {
        let digit = character.to_digit(base).ok_or(NumberError::Syntax)?;
        match value
            .checked_mul(u64::from(base))
            .and_then(|shifted| shifted.checked_add(u64::from(digit)))
        {
            Some(next) => value = next,
            None => overflow = true,
        }
    }
    if overflow {
        Err(NumberError::Range)
    } else {
        Ok(value)
    }
}

/// Return true when `text` matches the go-yaml v2 pattern
/// `^[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?$`.
fn is_yaml_style_float(text: &str) -> bool {
    let (_, rest) = split_sign(text);
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(index) => (&rest[..index], Some(&rest[index + 1..])),
        None => (rest, None),
    };
    let mantissa_ok = match mantissa.split_once('.') {
        Some(("", fraction)) => !fraction.is_empty() && all_digits(fraction),
        Some((whole, fraction)) => !whole.is_empty() && all_digits(whole) && all_digits(fraction),
        None => !mantissa.is_empty() && all_digits(mantissa),
    };
    let exponent_ok = exponent.is_none_or(|exponent| {
        let (_, digits) = split_sign(exponent);
        !digits.is_empty() && all_digits(digits)
    });
    mantissa_ok && exponent_ok
}

/// Return true when every character of `text` is an ASCII digit.
fn all_digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Return true when `text` parses to a finite float. Go `ParseFloat` gives
/// a range error for a value that overflows to an infinity.
fn is_finite_float(text: &str) -> bool {
    text.parse::<f64>().is_ok_and(f64::is_finite)
}

/// Return true when Go `strconv.ParseFloat(text, 64)` accepts `text`, which
/// starts with `.`.
///
/// Go accepts `.` and digits, an optional exponent, and underscores between
/// digits.
fn is_go_float(text: &str) -> bool {
    if !underscores_between_digits(text) {
        return false;
    }
    let plain = text.replace('_', "");
    is_yaml_style_float(&plain) && is_finite_float(&plain)
}

/// Return true when each underscore in `text` has a digit before and after it.
fn underscores_between_digits(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().all(|(index, byte)| {
        *byte != b'_'
            || (index > 0
                && bytes[index - 1].is_ascii_digit()
                && bytes.get(index + 1).is_some_and(u8::is_ascii_digit))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plain values that kubectl v1.36.1 refused in a string field with
    /// "cannot unmarshal number" or "unsupported value" (2026-12-08).
    const KUBECTL_NUMBERS: &[&str] = &[
        "0755",
        "017",
        "08",
        "0o17",
        "0x1F",
        "1_000",
        "1e3",
        ".inf",
        ".nan",
        "12",
        "1.5",
        "0b101",
        "-0b1",
        "+12",
        "1_",
        ".5",
        "-.inf",
        "0x_1F",
        "+0b1",
        "0B1",
        "-0b1_0",
        "1__0",
        ".5_0",
        "99999999999999999999",
        "1.",
        "+.5",
        "-0",
        "+0",
        "0_",
        "0o_7",
        "-0x1F",
        "+.inf",
        "1_000.5",
        "1e1_0",
        "0.5e+3",
        "-.5e-3",
        "0777777777777777777777777",
        "18446744073709551615",
        "18446744073709551616",
    ];

    /// Plain values that kubectl v1.36.1 kept as strings in a string field (2026-12-08).
    const KUBECTL_STRINGS: &[&str] = &[
        "2001-12-14",
        "2001-12-14T21:59:43Z",
        "190:20:30",
        "yES",
        "0x",
        "1:20",
        "0b2",
        "<<",
        "=",
        "1e999",
        "_1",
        "0o",
        "1e",
        ".",
        "+",
        "0x1p-2",
        "Infinity",
        "NaN",
        ".Nan",
        "0b",
        "1:2",
        "0x10000000000000000",
        "dev",
        "https://dev.example.invalid:6443",
    ];

    #[test]
    fn values_that_kubectl_reads_as_numbers_are_numbers() {
        for text in KUBECTL_NUMBERS {
            assert!(
                matches!(plain_type(text), PlainType::Integer | PlainType::Float),
                "{text:?}"
            );
        }
    }

    #[test]
    fn values_that_kubectl_keeps_as_strings_are_strings() {
        for text in KUBECTL_STRINGS {
            assert_eq!(plain_type(text), PlainType::String, "{text:?}");
        }
    }

    #[test]
    fn yaml_1_1_words_are_booleans_in_go_yaml_case_variants_only() {
        for text in [
            "y", "Y", "yes", "Yes", "YES", "on", "On", "ON", "true", "True", "TRUE",
        ] {
            assert_eq!(plain_type(text), PlainType::Bool(true), "{text:?}");
        }
        for text in [
            "n", "N", "no", "No", "NO", "off", "Off", "OFF", "false", "False", "FALSE",
        ] {
            assert_eq!(plain_type(text), PlainType::Bool(false), "{text:?}");
        }
        for text in ["yES", "oN", "tRUE", "nO", "OfF"] {
            assert_eq!(plain_type(text), PlainType::String, "{text:?}");
        }
    }

    #[test]
    fn null_words_are_null() {
        for text in ["", "~", "null", "Null", "NULL"] {
            assert_eq!(plain_type(text), PlainType::Null, "{text:?}");
        }
        assert_eq!(plain_type("nULL"), PlainType::String);
    }

    #[test]
    fn non_finite_words_are_numbers_in_every_listed_case() {
        for text in [
            ".nan", ".NaN", ".NAN", ".inf", ".Inf", ".INF", "+.inf", "+.Inf", "+.INF", "-.inf",
            "-.Inf", "-.INF",
        ] {
            assert_eq!(plain_type(text), PlainType::Float, "{text:?}");
        }
    }

    #[test]
    fn binary_with_a_sign_after_the_prefix_is_a_number() {
        for text in ["0b-1", "0b+1", "0b-101", "0b-1_0", "0b-0"] {
            assert_eq!(plain_type(text), PlainType::Integer, "{text:?}");
        }
    }

    #[test]
    fn integer_range_follows_go_parse_int_and_parse_uint() {
        assert_eq!(parse_int("9223372036854775807"), Ok(()));
        assert_eq!(parse_int("9223372036854775808"), Err(NumberError::Range));
        assert_eq!(parse_int("-9223372036854775808"), Ok(()));
        assert_eq!(parse_uint("18446744073709551615"), Ok(u64::MAX));
        assert_eq!(parse_uint("18446744073709551616"), Err(NumberError::Range));
        assert_eq!(parse_uint("0"), Ok(0));
        assert_eq!(parse_uint("0x"), Err(NumberError::Syntax));
        assert_eq!(parse_uint("09"), Err(NumberError::Syntax));
    }

    #[test]
    fn underscores_in_a_dot_float_need_digits_on_both_sides() {
        assert_eq!(plain_type(".5_0"), PlainType::Float);
        assert_eq!(plain_type("._5"), PlainType::String);
        assert_eq!(plain_type(".5_"), PlainType::String);
        assert_eq!(plain_type(".5__0"), PlainType::String);
    }

    #[test]
    fn integers_and_floats_are_told_apart() {
        for text in ["0755", "-0b1", "0x1F", "1_000", "18446744073709551615"] {
            assert_eq!(plain_type(text), PlainType::Integer, "{text:?}");
        }
        for text in [
            "1.5",
            "1e3",
            ".5",
            "1.",
            "99999999999999999999",
            "0777777777777777777777777",
        ] {
            assert_eq!(plain_type(text), PlainType::Float, "{text:?}");
        }
    }

    const STR: &str = "tag:yaml.org,2002:str";
    const BOOL: &str = "tag:yaml.org,2002:bool";
    const INT: &str = "tag:yaml.org,2002:int";
    const FLOAT: &str = "tag:yaml.org,2002:float";
    const NULL: &str = "tag:yaml.org,2002:null";

    /// Results of kubectl v1.36.1 for tagged scalars (2026-12-08).
    #[test]
    fn tagged_scalars_read_like_kubectl() {
        assert_eq!(tagged_type("!foo", "0755"), Ok(PlainType::String));
        assert_eq!(tagged_type("!foo", "true"), Ok(PlainType::String));
        assert_eq!(tagged_type("!foo", "~"), Ok(PlainType::String));
        assert_eq!(tagged_type("!", "0755"), Ok(PlainType::String));
        assert_eq!(tagged_type(STR, "0755"), Ok(PlainType::String));
        assert_eq!(tagged_type(STR, "~"), Ok(PlainType::String));
        assert_eq!(tagged_type(INT, "0755"), Ok(PlainType::Integer));
        assert_eq!(tagged_type(INT, "12"), Ok(PlainType::Integer));
        assert_eq!(tagged_type(FLOAT, "1"), Ok(PlainType::Float));
        assert_eq!(tagged_type(NULL, "~"), Ok(PlainType::Null));
        assert_eq!(tagged_type(BOOL, "yes"), Ok(PlainType::Bool(true)));
        assert_eq!(tagged_type(BOOL, "true"), Ok(PlainType::Bool(true)));
    }

    /// Tagged scalars that kubectl v1.36.1 refused with "cannot decode" (2026-12-08).
    #[test]
    fn tagged_scalars_that_kubectl_refuses_are_errors() {
        assert_eq!(tagged_type(NULL, "x"), Err(TagError::Mismatch));
        assert_eq!(tagged_type(BOOL, "yES"), Err(TagError::Mismatch));
        assert_eq!(tagged_type(BOOL, "tRUE"), Err(TagError::Mismatch));
        assert_eq!(tagged_type(BOOL, "~"), Err(TagError::Mismatch));
        assert_eq!(tagged_type(INT, "1.5"), Err(TagError::Mismatch));
        assert_eq!(
            tagged_type("tag:yaml.org,2002:binary", "ZGV2"),
            Err(TagError::Unsupported)
        );
        assert_eq!(
            tagged_type("tag:yaml.org,2002:timestamp", "2001-12-14"),
            Err(TagError::Unsupported)
        );
    }
}
