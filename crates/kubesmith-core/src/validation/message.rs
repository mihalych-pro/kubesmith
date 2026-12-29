//! Localized diagnostic messages (the text area `diagnostics`) and the placeholder check.

use std::collections::BTreeSet;
use std::fmt;

use super::{Code, Diagnostic};
use crate::i18n::{self, Language, display_names, interpolate, placeholders};

/// The name of the text area of the diagnostic messages.
pub const AREA: &str = "diagnostics";

/// The field of a message entry that holds the text with `{name}` placeholders.
pub(crate) const MESSAGE_FIELD: &str = "message";

/// Return the message of `diagnostic` in `language`, with its arguments put in.
///
/// When `language` has no entry for the code, the function uses the English text. A
/// placeholder without an argument stays as it is.
pub fn message(diagnostic: &Diagnostic, language: Language) -> String {
    render(diagnostic, language, template)
}

/// Return the message of `diagnostic` with the text that `text` gives for its code. Without a
/// text, the message is the code id.
fn render<'a>(
    diagnostic: &Diagnostic,
    language: Language,
    text: impl Fn(Code, Language) -> Option<&'a str>,
) -> String {
    let template = text(diagnostic.code, language).unwrap_or(diagnostic.code.as_str());
    interpolate(template, &diagnostic.args)
}

/// A translation whose placeholders differ from the placeholders of the English text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceholderMismatch {
    /// The language of the translation.
    pub language: Language,
    /// The code of the message.
    pub code: Code,
    /// The placeholder names of the English text.
    pub expected: BTreeSet<String>,
    /// The placeholder names of the translation.
    pub found: BTreeSet<String>,
}

impl fmt::Display for PlaceholderMismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {}: {}: placeholders {}, expected {}",
            AREA,
            self.language,
            self.code,
            display_names(&self.found),
            display_names(&self.expected)
        )
    }
}

/// Return every translation of the embedded messages whose placeholders differ from English.
/// An empty list means that the placeholders agree.
pub fn placeholder_mismatches() -> Vec<PlaceholderMismatch> {
    find_mismatches(template)
}

/// Return the message text of `code` in `language`, with the English fallback of `i18n::text`.
fn template(code: Code, language: Language) -> Option<&'static str> {
    i18n::text(AREA, code.as_str(), language)?.field(MESSAGE_FIELD)
}

/// Compare the placeholders of each translation that `text` gives with those of English.
fn find_mismatches<'a>(
    text: impl Fn(Code, Language) -> Option<&'a str>,
) -> Vec<PlaceholderMismatch> {
    let mut mismatches = Vec::new();
    for code in Code::ALL {
        let Some(english) = text(code, Language::En) else {
            continue;
        };
        let expected = placeholders(english);
        for language in &Language::ALL[1..] {
            let Some(translation) = text(code, *language) else {
                continue;
            };
            let found = placeholders(translation);
            if found != expected {
                mismatches.push(PlaceholderMismatch {
                    language: *language,
                    code,
                    expected: expected.clone(),
                    found,
                });
            }
        }
    }
    mismatches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml::YamlPath;
    use std::collections::HashMap;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn placeholders_finds_each_name_once() {
        assert_eq!(
            placeholders("Context \"{context}\" names \"{cluster}\" and {context}."),
            set(&["cluster", "context"])
        );
    }

    #[test]
    fn placeholders_skips_braces_that_are_no_placeholder() {
        assert_eq!(placeholders("{} {Name} {a b} {x-1}"), set(&["x-1"]));
        assert_eq!(placeholders("{{user}"), set(&["user"]));
    }

    #[test]
    fn fill_puts_in_the_arguments() {
        let args = [
            ("context", "dev".to_owned()),
            ("cluster", "prod".to_owned()),
        ];
        assert_eq!(
            interpolate("Context \"{context}\": no cluster \"{cluster}\".", &args),
            "Context \"dev\": no cluster \"prod\"."
        );
    }

    #[test]
    fn fill_keeps_a_placeholder_without_argument_and_other_braces() {
        assert_eq!(
            interpolate("{a} {} {b}", &[("b", "x".to_owned())]),
            "{a} {} x"
        );
    }

    #[test]
    fn fill_does_not_read_placeholders_inside_values() {
        assert_eq!(
            interpolate("{a}{b}", &[("a", "{b}".to_owned()), ("b", "2".to_owned())]),
            "{b}2"
        );
    }

    #[test]
    fn render_puts_the_names_into_the_text_of_the_language() {
        let diagnostic = Diagnostic::new(Code::ContextUserNotFound, YamlPath::root())
            .arg("context", "dev-context")
            .arg("user", "admin");
        assert_eq!(
            render(&diagnostic, Language::Ru, sample_text),
            "Контекст «dev-context»: нет пользователя «admin»."
        );
    }

    #[test]
    fn render_gives_the_code_id_without_a_text() {
        let diagnostic = Diagnostic::new(Code::ConfigEmpty, YamlPath::root());
        assert_eq!(
            render(&diagnostic, Language::De, sample_text),
            "config-empty"
        );
    }

    /// In-memory messages of two codes: Spanish uses `{usuario}` for `context-user-not-found`,
    /// German has no entry, and Chinese drops a placeholder of `tls-insecure`.
    fn sample_text(code: Code, language: Language) -> Option<&'static str> {
        let texts: HashMap<(Code, Language), &'static str> = [
            (
                (Code::ContextUserNotFound, Language::En),
                "Context \"{context}\": no user \"{user}\".",
            ),
            (
                (Code::ContextUserNotFound, Language::Ru),
                "Контекст «{context}»: нет пользователя «{user}».",
            ),
            (
                (Code::ContextUserNotFound, Language::Es),
                "Contexto «{context}»: no existe el usuario «{usuario}».",
            ),
            (
                (Code::ContextUserNotFound, Language::Zh),
                "上下文“{context}”：没有用户“{user}”。",
            ),
            (
                (Code::TlsInsecure, Language::En),
                "Cluster \"{cluster}\" skips TLS.",
            ),
            ((Code::TlsInsecure, Language::Zh), "集群跳过 TLS 验证。"),
        ]
        .into_iter()
        .collect();
        texts.get(&(code, language)).copied()
    }

    #[test]
    fn find_mismatches_names_the_language_and_the_code() {
        let mismatches = find_mismatches(sample_text);
        assert_eq!(
            mismatches,
            [
                PlaceholderMismatch {
                    language: Language::Es,
                    code: Code::ContextUserNotFound,
                    expected: set(&["context", "user"]),
                    found: set(&["context", "usuario"]),
                },
                PlaceholderMismatch {
                    language: Language::Zh,
                    code: Code::TlsInsecure,
                    expected: set(&["cluster"]),
                    found: set(&[]),
                },
            ]
        );
    }

    #[test]
    fn a_mismatch_line_names_area_language_code_and_placeholders() {
        let lines: Vec<String> = find_mismatches(sample_text)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            lines,
            [
                "diagnostics: es: context-user-not-found: placeholders {context}, {usuario}, expected {context}, {user}",
                "diagnostics: zh: tls-insecure: placeholders none, expected {cluster}",
            ]
        );
    }
}
