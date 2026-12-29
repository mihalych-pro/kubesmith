//! Languages of the user-facing texts.

use std::fmt;
use std::str::FromStr;

/// A language of the user-facing texts. English is the source language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    En,
    Ru,
    Es,
    De,
    Zh,
}

impl Language {
    /// All languages, in the order of their text files.
    pub const ALL: [Language; 5] = [
        Language::En,
        Language::Ru,
        Language::Es,
        Language::De,
        Language::Zh,
    ];

    /// Return the language code, for example `ru`.
    pub fn code(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Ru => "ru",
            Language::Es => "es",
            Language::De => "de",
            Language::Zh => "zh",
        }
    }

    /// Return the position of the language in `ALL`.
    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

impl fmt::Display for Language {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

/// The error for a language code that is not supported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownLanguage(pub String);

impl fmt::Display for UnknownLanguage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "unknown language code {:?}, expected one of en, ru, es, de, zh",
            self.0
        )
    }
}

impl std::error::Error for UnknownLanguage {}

impl FromStr for Language {
    type Err = UnknownLanguage;

    /// Parse a language code such as `ru`. The comparison ignores ASCII case.
    fn from_str(code: &str) -> Result<Self, Self::Err> {
        Language::ALL
            .into_iter()
            .find(|language| language.code().eq_ignore_ascii_case(code))
            .ok_or_else(|| UnknownLanguage(code.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_code_back_to_its_language() {
        for language in Language::ALL {
            assert_eq!(language.code().parse::<Language>(), Ok(language));
        }
    }

    #[test]
    fn parse_ignores_ascii_case() {
        assert_eq!("RU".parse::<Language>(), Ok(Language::Ru));
        assert_eq!("Zh".parse::<Language>(), Ok(Language::Zh));
    }

    #[test]
    fn parse_rejects_an_unknown_code_and_names_it() {
        let error = "fr".parse::<Language>().unwrap_err();
        assert_eq!(error, UnknownLanguage("fr".to_owned()));
        assert!(error.to_string().contains("\"fr\""));
    }

    #[test]
    fn parse_rejects_a_region_tag() {
        assert!("ru-RU".parse::<Language>().is_err());
        assert!("".parse::<Language>().is_err());
    }

    #[test]
    fn display_writes_the_code() {
        assert_eq!(Language::De.to_string(), "de");
    }
}
