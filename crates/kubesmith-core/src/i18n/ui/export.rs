use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use super::{AREA, FIELDS, KEYS};
use crate::i18n::{self, Entry, Language, MissingText, TextProblem};
use crate::inspect::claims;
use crate::schema::{self, HelpProblem, MissingHelp};

const SCHEMA_PATHS: &[&str] = &[
    "NamedCluster.name",
    "Cluster.server",
    "Cluster.tls-server-name",
    "Cluster.insecure-skip-tls-verify",
    "Cluster.certificate-authority",
    "Cluster.certificate-authority-data",
    "Cluster.proxy-url",
    "Cluster.disable-compression",
    "Cluster.extensions",
    "NamedAuthInfo.name",
    "NamedAuthInfo.user",
    "AuthInfo.client-certificate",
    "AuthInfo.client-certificate-data",
    "AuthInfo.client-key",
    "AuthInfo.client-key-data",
    "AuthInfo.token",
    "AuthInfo.tokenFile",
    "AuthInfo.as",
    "AuthInfo.as-uid",
    "AuthInfo.as-groups",
    "AuthInfo.as-user-extra",
    "AuthInfo.username",
    "AuthInfo.password",
    "AuthInfo.auth-provider",
    "AuthInfo.exec",
    "AuthInfo.extensions",
    "AuthProviderConfig.name",
    "AuthProviderConfig.config",
    "ExecConfig.command",
    "ExecConfig.args",
    "ExecConfig.env",
    "ExecConfig.apiVersion",
    "ExecConfig.installHint",
    "ExecConfig.provideClusterInfo",
    "ExecConfig.interactiveMode",
    "ExecConfig.interactiveMode.enum.Never",
    "ExecConfig.interactiveMode.enum.IfAvailable",
    "ExecConfig.interactiveMode.enum.Always",
    "ExecEnvVar.name",
    "ExecEnvVar.value",
    "NamedContext.name",
    "Context.cluster",
    "Context.user",
    "Context.namespace",
];

/// A shared UI text could not be exported.
#[derive(Debug)]
pub enum ExportError {
    Text(MissingText),
    Schema(MissingHelp),
    Json(serde_json::Error),
}

impl fmt::Display for ExportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(problem) => fmt::Display::fmt(problem, formatter),
            Self::Schema(problem) => write!(formatter, "schema: {problem}"),
            Self::Json(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for ExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Text(_) | Self::Schema(_) => None,
            Self::Json(error) => Some(error),
        }
    }
}

/// Export UI texts as a UTF-8 JSON map of language codes, keys and text fields.
/// Map schema titles and hints to label and help. Export claim titles and descriptions
/// under keys prefixed with `jwt-claim.`.
/// Use the English entry when a translation is incomplete. Keep placeholders in the text.
///
/// # Errors
///
/// Return an error if a required entry or field is unavailable after fallback, or if JSON
/// serialization fails.
pub fn export_json() -> Result<Vec<u8>, ExportError> {
    render(
        KEYS,
        SCHEMA_PATHS,
        &claims::KNOWN_CLAIMS,
        |key, language| i18n::text(AREA, key, language),
    )
}

fn render<'a>(
    keys: &[&str],
    paths: &[&str],
    claim_names: &[&str],
    lookup: impl Fn(&str, Language) -> Option<&'a Entry>,
) -> Result<Vec<u8>, ExportError> {
    let mut languages = BTreeMap::new();
    for language in Language::ALL {
        let mut entries = BTreeMap::new();
        for &key in keys {
            let missing = |problem| {
                ExportError::Text(MissingText {
                    area: AREA,
                    language,
                    key: key.to_owned(),
                    problem,
                })
            };
            let entry = lookup(key, language).ok_or_else(|| missing(TextProblem::NoEntry))?;
            let mut fields = BTreeMap::new();
            for &field in FIELDS {
                let value = entry
                    .field(field)
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| missing(TextProblem::EmptyFields(vec![field])))?;
                fields.insert(field, value);
            }
            entries.insert(Cow::Borrowed(key), fields);
        }
        for &path in paths {
            let missing = |problem| {
                ExportError::Schema(MissingHelp {
                    language,
                    path: path.to_owned(),
                    problem,
                })
            };
            let help = schema::help(path, language).ok_or_else(|| missing(HelpProblem::NoEntry))?;
            let empty = help.empty_fields();
            if !empty.is_empty() {
                return Err(missing(HelpProblem::EmptyFields(empty)));
            }
            entries.insert(
                Cow::Borrowed(path),
                BTreeMap::from([("label", help.title.as_str()), ("help", help.hint.as_str())]),
            );
        }
        for &name in claim_names {
            let missing = |problem| {
                ExportError::Text(MissingText {
                    area: claims::AREA,
                    language,
                    key: name.to_owned(),
                    problem,
                })
            };
            let text =
                claims::claim_text(name, language).ok_or_else(|| missing(TextProblem::NoEntry))?;
            let mut empty = Vec::new();
            if text.title.trim().is_empty() {
                empty.push(claims::TITLE_FIELD);
            }
            if text.description.trim().is_empty() {
                empty.push(claims::DESCRIPTION_FIELD);
            }
            if !empty.is_empty() {
                return Err(missing(TextProblem::EmptyFields(empty)));
            }
            entries.insert(
                Cow::Owned(format!("jwt-claim.{name}")),
                BTreeMap::from([("label", text.title), ("help", text.description)]),
            );
        }
        languages.insert(language.code(), entries);
    }

    let mut json = serde_json::to_vec_pretty(&languages).map_err(ExportError::Json)?;
    json.push(b'\n');
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Area, AreaTexts};

    static FIXTURE: Area = Area {
        name: AREA,
        keys: &["example"],
        fields: FIELDS,
        texts: ["{}"; 5],
    };

    #[test]
    fn exports_whole_entry_fallback_and_preserves_literal_text() {
        let english = r#"
example:
  label: 'Path "demo\file" <example> {name}'
  help: "Line one\nLine two\t\u001b 中文"
  extra: Ignore this field.
unused:
  label: Ignore this entry.
  help: Ignore this help.
"#;
        let german = "example:\n  label: Beispiel\n  help: '  '\n";
        let chinese = "example:\n  label: '示例 {name}'\n  help: 查看文件。\n";
        let texts = AreaTexts::parse(&FIXTURE, [english, "{}", "{}", german, chinese]).unwrap();
        let bytes = render(FIXTURE.keys, &[], &[], |key, language| {
            texts.text(key, language)
        })
        .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

        assert_eq!(
            json["en"]["example"]["label"],
            r#"Path "demo\file" <example> {name}"#
        );
        assert_eq!(
            json["en"]["example"]["help"],
            "Line one\nLine two\t\u{1b} 中文"
        );
        assert_eq!(json["de"]["example"], json["en"]["example"]);
        assert_eq!(json["ru"]["example"], json["en"]["example"]);
        assert_eq!(json["zh"]["example"]["label"], "示例 {name}");
        assert_eq!(json["zh"]["example"]["help"], "查看文件。");
        assert!(json["en"].get("unused").is_none());
        assert!(json["en"]["example"].get("extra").is_none());
    }

    #[test]
    fn projects_field_titles_and_hints_with_ui_templates() {
        let bytes = export_json().unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for language in Language::ALL {
            let entries = &json[language.code()];
            let field = schema::help("Cluster.server", language).unwrap();
            assert_eq!(entries["Cluster.server"]["label"], field.title);
            assert_eq!(entries["Cluster.server"]["help"], field.hint);
            let template = entries["cluster-replace-protected"]["label"]
                .as_str()
                .unwrap();
            let rendered = i18n::interpolate(template, &[("field", &field.title)]);
            assert!(rendered.contains(&field.title));
        }
    }

    #[test]
    fn projects_user_field_help_and_jwt_claims_from_the_shared_sources() {
        let bytes = export_json().unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for language in Language::ALL {
            let entries = &json[language.code()];
            for path in [
                "NamedAuthInfo.name",
                "AuthInfo.tokenFile",
                "AuthProviderConfig.config",
                "ExecConfig.interactiveMode.enum.IfAvailable",
                "ExecEnvVar.value",
            ] {
                let field = schema::help(path, language).unwrap();
                assert_eq!(entries[path]["label"], field.title);
                assert_eq!(entries[path]["help"], field.hint);
            }
            for name in claims::KNOWN_CLAIMS {
                let claim = claims::claim_text(name, language).unwrap();
                let key = format!("jwt-claim.{name}");
                assert_eq!(entries[&key]["label"], claim.title);
                assert_eq!(entries[&key]["help"], claim.description);
            }
        }
    }

    #[test]
    fn reports_an_unknown_claim_key() {
        let error = render(&[], &[], &["unknown"], |_, _| None).unwrap_err();
        assert_eq!(error.to_string(), "jwt-claims: en: unknown: no entry");
    }

    #[test]
    fn reports_an_unknown_schema_path() {
        let error = render(&[], &["Cluster.unknown"], &[], |_, _| None).unwrap_err();
        assert_eq!(
            error.to_string(),
            "schema: en: Cluster.unknown: no help entry"
        );
    }

    #[test]
    fn reports_a_missing_english_entry() {
        let texts = AreaTexts::parse(&FIXTURE, ["{}"; 5]).unwrap();
        let error = render(FIXTURE.keys, &[], &[], |key, language| {
            texts.text(key, language)
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "ui: en: example: no entry");
    }

    #[test]
    fn reports_an_empty_english_field() {
        let texts = AreaTexts::parse(&FIXTURE, ["example:\n  label: Example\n"; 5]).unwrap();
        let error = render(FIXTURE.keys, &[], &[], |key, language| {
            texts.text(key, language)
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "ui: en: example: empty fields: help");
    }
}
