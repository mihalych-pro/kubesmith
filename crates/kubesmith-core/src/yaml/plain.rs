//! The rule that decides when a string can be written without quotes.
//!
//! The rule is an allow list. A string is plain only when every YAML reader
//! that kubeconfig tools use reads the plain form back as the same string.
//! kubectl uses go-yaml v2, which resolves plain scalars by YAML 1.1 rules
//! and ends a plain scalar in a flow collection at `?` and `:`. All other
//! strings get quotes.

/// The kind of collection that holds a scalar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Context {
    /// A block mapping or a block sequence.
    Block,
    /// A flow mapping `{...}` or a flow sequence `[...]`.
    Flow,
}

/// Words that YAML 1.1 resolves to a boolean or to null, compared without case.
// Sources: https://yaml.org/type/bool.html and https://yaml.org/type/null.html
const RESERVED_WORDS: [&str; 9] = ["y", "n", "yes", "no", "on", "off", "true", "false", "null"];

/// Return true when `character` can appear in a plain string in `context`.
fn is_safe(character: char, context: Context) -> bool {
    character.is_ascii_alphanumeric()
        || matches!(character, '-' | '.' | '_' | '/' | '@' | '=' | '+' | '~')
        || (context == Context::Block && matches!(character, ':' | '?' | '%'))
}

/// Return true when `text` can be written as a plain scalar in `context`.
///
/// The first character is an ASCII letter or `/`, so no number, timestamp,
/// `.inf`, `~` or `<<` form can match. Only the reserved words remain.
pub(super) fn can_be_plain(text: &str, context: Context) -> bool {
    let Some(first) = text.chars().next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '/')
        && text.chars().all(|character| is_safe(character, context))
        && !text.ends_with(':')
        && !RESERVED_WORDS
            .iter()
            .any(|word| text.eq_ignore_ascii_case(word))
}

/// Values that YAML 1.1, the YAML 1.2 core schema or go-yaml v2 resolve to
/// a type other than string when they are written plain.
#[cfg(test)]
pub(super) const NON_STRING_SAMPLES: &[&str] = &[
    "y",
    "Y",
    "yes",
    "Yes",
    "YES",
    "n",
    "N",
    "no",
    "No",
    "NO",
    "true",
    "True",
    "TRUE",
    "false",
    "False",
    "FALSE",
    "on",
    "On",
    "ON",
    "off",
    "Off",
    "OFF",
    "~",
    "null",
    "Null",
    "NULL",
    "",
    "0b1010_0111",
    "-0b1",
    "+0b0",
    "0_7",
    "014",
    "-0_17",
    "0",
    "-0",
    "+12",
    "1_000",
    "+1_0",
    "685_230",
    "0x_1F",
    "0x1f",
    "-0xA",
    "190:20:30",
    "1:20",
    "-1:20",
    "1_000.5",
    "6.8523015e+5",
    "685.230_15e+03",
    "0.",
    "-.5",
    ".5",
    "1.2.3",
    "190:20:30.15",
    ".inf",
    "-.Inf",
    "+.INF",
    ".nan",
    ".NaN",
    ".NAN",
    "2001-12-14",
    "2001-12-14t21:59:43.10-05:00",
    "2001-12-14 21:59:43.10 -5",
    "2001-12-15T02:59:43.1Z",
    "2001-12-14\t21:59:43.10Z",
    "-19",
    "+7",
    "007",
    "0o7",
    "0o17",
    "0x3A",
    "0xff",
    "-0.0",
    "+12e03",
    "-2E+05",
    "1e3",
    "1E-3",
    "1_0e3",
    "0B1",
    "0O17",
    "0X1F",
    "0b1_0",
    "1_2.5e1_0",
    "2026-1-2",
    "2026-12-7",
    "<<",
    "0b-1",
    "0b+1",
    "0b-101",
    "0b-1_0",
    "0b-0",
];

#[cfg(test)]
mod tests {
    use super::*;

    const ORDINARY: [&str; 16] = [
        "dev",
        "prod-eu-1",
        "kind-kind",
        "v1",
        "Never",
        "client.authentication.k8s.io/v1beta1",
        "https://api.example.invalid:6443/path?x=1",
        "arn:aws:eks:eu-west-1:123456789012:cluster/demo",
        "/home/u/.kube/ca.crt",
        "us-east-1",
        "gke_example-project_europe-west1_example",
        "RklDVElPTkFMLUNBLURBVEE=",
        "user@example.invalid",
        "yes-please",
        "nothing",
        "a%20b",
    ];

    #[test]
    fn ordinary_values_stay_plain_in_block_context() {
        for text in ORDINARY {
            assert!(can_be_plain(text, Context::Block), "{text:?} stays plain");
        }
    }

    #[test]
    fn non_string_forms_need_quotes_in_every_context() {
        for text in NON_STRING_SAMPLES {
            assert!(!can_be_plain(text, Context::Block), "{text:?} needs quotes");
            assert!(!can_be_plain(text, Context::Flow), "{text:?} needs quotes");
        }
    }

    #[test]
    fn reserved_words_need_quotes_in_any_case() {
        for text in ["NuLL", "yEs", "oN", "tRUE", "FaLsE", "OfF", "No"] {
            assert!(!can_be_plain(text, Context::Block), "{text:?} needs quotes");
        }
    }

    #[test]
    fn flow_context_quotes_question_mark_colon_and_percent() {
        for text in [
            "a?b",
            "https://oidc.example.invalid/auth?client=kube",
            "arn:aws:eks:eu-west-1:123456789012:cluster/demo",
            "a%20b",
        ] {
            assert!(
                can_be_plain(text, Context::Block),
                "{text:?} plain in block"
            );
            assert!(
                !can_be_plain(text, Context::Flow),
                "{text:?} quoted in flow"
            );
        }
        assert!(can_be_plain("prod-eu-1", Context::Flow));
    }

    #[test]
    fn unsafe_start_end_or_characters_need_quotes() {
        for text in [
            "--region",
            "1.2.3.4",
            "9fictional",
            ".kube",
            "~user",
            "key:",
            "a b",
            "a#b",
            "a,b",
            "a[b",
            "a{b",
            "a'b",
            "a\"b",
            "a*b",
            "a&b",
            "a!b",
            "a|b",
            "a>b",
            "a\tb",
            "größe",
            "line\nbreak",
        ] {
            assert!(!can_be_plain(text, Context::Block), "{text:?} needs quotes");
        }
    }
}
