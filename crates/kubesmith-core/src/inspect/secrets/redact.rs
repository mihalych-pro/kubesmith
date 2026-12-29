//! A copy of a kubeconfig without its secret values, for sharing.

use std::fmt;

use crate::model::{Config, Kubeconfig, line_scalars};
use crate::yaml::{PathSegment, Scalar, YamlPath};

use super::{
    SecretKind, SecretLocation, SecretPart, SecretPatterns, locations_with_user_review,
    replace_range, secret_args, server_user_info, url_user_info,
};

/// The placeholder of a secret string and of a secret part of an exec
/// argument.
pub const PLACEHOLDER: &str = "<redacted>";

/// The placeholder of a secret `*-data` value: the base64 text of
/// `<redacted>`, because kubectl refuses a `*-data` value that is not
/// base64.
pub const DATA_PLACEHOLDER: &str = "PHJlZGFjdGVkPg==";

/// The placeholder of the user info of a URL. kubectl refuses `<` and `>`
/// in the user info of `proxy-url`.
pub const USER_INFO_PLACEHOLDER: &str = "redacted";

/// The shortest secret value, in characters, that the text check of
/// [`redact`] looks for.
const SHORTEST_CHECKED_SECRET: usize = 8;

/// The keys of `auth-provider.config` whose values are not secret. Redaction
/// replaces their values, but the text check of [`redact`] does not look for
/// them, because a client ID or an issuer URL often appears in other places
/// of a file. The keys come from the client-go oidc plugin.
const PUBLIC_CONFIG_KEYS: [&str; 4] = [
    "client-id",
    "idp-issuer-url",
    "idp-certificate-authority",
    "extra-scopes",
];

/// The text of a redacted copy.
///
/// `Debug` shows only the length of the text, because the text keeps
/// comments and unknown fields, which can hold secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct Redacted {
    text: String,
    replaced: usize,
}

impl Redacted {
    /// Return the text of the copy.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Return the text of the copy and drop the rest.
    pub fn into_text(self) -> String {
        self.text
    }

    /// Return the number of values that the copy holds a placeholder for.
    pub fn replaced(&self) -> usize {
        self.replaced
    }
}

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Redacted")
            .field("len", &self.text.len())
            .field("replaced", &self.replaced)
            .finish()
    }
}

/// The place of a secret value that stays in a redacted copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretPlace {
    /// A path of the strict view of the copy.
    Path(YamlPath),
    /// A line of the copy text, starting at 1.
    Line(usize),
}

/// An error of [`redact`]. No error holds a secret value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedactError {
    /// A secret value of the input stays in the copy, for example through a
    /// merge key, an anchor or a comment.
    SecretRemains {
        /// The place of the value.
        place: SecretPlace,
    },
    /// The secret value at this path cannot be replaced, for example
    /// because its key is not a string and a path cannot address it.
    CannotReplace {
        /// The path of the value.
        path: YamlPath,
    },
    /// The copy is not a valid kubeconfig after the replacements.
    InvalidCopy,
}

impl fmt::Display for RedactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SecretRemains {
                place: SecretPlace::Path(path),
            } => write!(
                f,
                "a secret value stays at {} of the redacted copy",
                path_text(path)
            ),
            Self::SecretRemains {
                place: SecretPlace::Line(line),
            } => write!(
                f,
                "a secret value stays in line {line} of the redacted copy"
            ),
            Self::CannotReplace { path } => {
                write!(
                    f,
                    "the secret value at {} cannot be replaced",
                    path_text(path)
                )
            }
            Self::InvalidCopy => f.write_str("the redacted copy is not a valid kubeconfig"),
        }
    }
}

impl std::error::Error for RedactError {}

/// Return true when `value` is a placeholder of [`redact`]: `<redacted>`,
/// `PHJlZGFjdGVkPg==`, or a URL whose user info is `redacted`.
pub fn is_placeholder(value: &str) -> bool {
    value == PLACEHOLDER
        || value == DATA_PLACEHOLDER
        || server_user_info(value).is_some_and(|range| &value[range] == USER_INFO_PLACEHOLDER)
}

/// Return a copy of the text of `config` with a placeholder in place of
/// each secret value that [`super::locations`] finds with `patterns`.
///
/// `config` does not change. Bytes outside the replaced values stay as they
/// are. A value that is a placeholder already stays as it is.
///
/// # Errors
///
/// Returns [`RedactError::SecretRemains`] when the strict view of the copy
/// still holds a secret value, or when the copy text still holds a secret
/// value of the input with 8 or more characters. Returns
/// [`RedactError::CannotReplace`] when a path cannot address a secret value,
/// and [`RedactError::InvalidCopy`] when the copy does not parse.
pub fn redact(config: &Kubeconfig, patterns: &SecretPatterns) -> Result<Redacted, RedactError> {
    redact_with_user_review(config, patterns, &[])
}

/// Export with trusted user positions for the exact document revision.
/// All unreviewed manual markers retain the conservative classification.
pub fn redact_with_user_review(
    config: &Kubeconfig,
    patterns: &SecretPatterns,
    reviewed_users: &[usize],
) -> Result<Redacted, RedactError> {
    let found = locations_with_user_review(config, patterns, reviewed_users);
    let mut edits = Vec::new();
    for location in &found {
        if let Some(text) = replacement(config, location)? {
            edits.push((location.path.clone(), text));
        }
    }
    let mut document = config.document().clone();
    let mut failed = None;
    document
        .batch(|batch| {
            for (path, text) in &edits {
                batch
                    .replace_with_scalar(path, Scalar::String(text.clone()))
                    .inspect_err(|_| failed = Some(path.clone()))?;
            }
            Ok(())
        })
        .map_err(|_| match failed {
            Some(path) => RedactError::CannotReplace { path },
            None => RedactError::InvalidCopy,
        })?;
    let text = document.render();
    let copy = Kubeconfig::parse(&text).map_err(|_| RedactError::InvalidCopy)?;
    check_view(copy.view(), patterns)?;
    for item in locations_with_user_review(&copy, patterns, reviewed_users) {
        if let Some(value) = item.value
            && !is_placeholder_part(item.kind, value.expose())
        {
            return Err(RedactError::SecretRemains {
                place: SecretPlace::Path(item.path),
            });
        }
    }
    check_text(&text, config.view(), &found, patterns)?;
    Ok(Redacted {
        text,
        replaced: edits.len(),
    })
}

/// Return the new text of the value at `location`, or `None` when the
/// secret part is a placeholder already.
fn replacement(
    config: &Kubeconfig,
    location: &SecretLocation,
) -> Result<Option<String>, RedactError> {
    if let Some(value) = &location.value
        && is_placeholder_part(location.kind, value.expose())
    {
        return Ok(None);
    }
    let protects_list = matches!(
        location.path.segments().last(), Some(PathSegment::Key(key)) if key == "args"
    );
    if location.value.is_none() && (is_map_property(&location.path) || protects_list) {
        // A scalar in place of an alias, a tagged node or a sequence would
        // give a value of the wrong type to every user of the node.
        return Err(RedactError::CannotReplace {
            path: location.path.clone(),
        });
    }
    let range = match &location.part {
        SecretPart::Whole => return Ok(Some(whole_placeholder(location).to_owned())),
        SecretPart::Range(range) => range.clone(),
    };
    let Some(Scalar::String(current)) = config.document().scalar(&location.path) else {
        return Err(RedactError::CannotReplace {
            path: location.path.clone(),
        });
    };
    let placeholder = match location.kind {
        SecretKind::UrlUserInfo => USER_INFO_PLACEHOLDER,
        SecretKind::Field | SecretKind::ExecArgument => PLACEHOLDER,
    };
    Ok(Some(replace_range(&current, range, placeholder)))
}

/// Return the placeholder of a whole value at `location`.
fn whole_placeholder(location: &SecretLocation) -> &'static str {
    let is_data = matches!(
        location.path.segments().last(),
        Some(PathSegment::Key(key)) if key.ends_with("-data")
    );
    if location.kind == SecretKind::Field && is_data {
        DATA_PLACEHOLDER
    } else {
        PLACEHOLDER
    }
}

/// Return true when `part` is the placeholder of a secret part of `kind`.
fn is_placeholder_part(kind: SecretKind, part: &str) -> bool {
    match kind {
        SecretKind::Field => part == PLACEHOLDER || part == DATA_PLACEHOLDER,
        SecretKind::ExecArgument => part == PLACEHOLDER,
        SecretKind::UrlUserInfo => part == USER_INFO_PLACEHOLDER,
    }
}

/// Return an error when the strict view `view` of the copy holds a secret
/// part that is not a placeholder.
fn check_view(view: &Config, patterns: &SecretPatterns) -> Result<(), RedactError> {
    match view_secrets(view, patterns)
        .into_iter()
        .find(|secret| !is_placeholder_part(secret.kind, &secret.text))
    {
        Some(secret) => Err(RedactError::SecretRemains {
            place: SecretPlace::Path(secret.path),
        }),
        None => Ok(()),
    }
}

/// Return an error with the first line of `text` that holds a secret value
/// of the input with 8 or more characters. The check looks at the raw text,
/// which holds the comments, and at the text of each scalar after escape
/// processing and line folding. The secret values of the input
/// are those of `found` and of the strict view `input`, without the values
/// of [`PUBLIC_CONFIG_KEYS`].
fn check_text(
    text: &str,
    input: &Config,
    found: &[SecretLocation],
    patterns: &SecretPatterns,
) -> Result<(), RedactError> {
    let from_view = view_secrets(input, patterns)
        .into_iter()
        .filter(|secret| !is_public_config_value(&secret.path))
        .map(|secret| (secret.kind, secret.text));
    let from_document = found.iter().filter_map(|location| {
        if is_public_config_value(&location.path) {
            return None;
        }
        let value = location.value.as_ref()?;
        Some((location.kind, value.expose().to_owned()))
    });
    let secrets: Vec<String> = from_view
        .chain(from_document)
        .filter(|(kind, value)| {
            value.chars().count() >= SHORTEST_CHECKED_SECRET && !is_placeholder_part(*kind, value)
        })
        .map(|(_, value)| value)
        .collect();
    if secrets.is_empty() {
        return Ok(());
    }
    let scalars = line_scalars(text).map_err(|_| RedactError::InvalidCopy)?;
    let in_text = secrets
        .iter()
        .filter_map(|secret| text.find(secret.as_str()))
        .map(|offset| line_of(text, offset));
    let in_scalars = scalars
        .iter()
        .filter(|scalar| {
            secrets
                .iter()
                .any(|secret| scalar.text.contains(secret.as_str()))
        })
        .map(|scalar| scalar.line);
    match in_text.chain(in_scalars).min() {
        Some(line) => Err(RedactError::SecretRemains {
            place: SecretPlace::Line(line),
        }),
        None => Ok(()),
    }
}

/// Return true when `path` leads to `auth-provider.config`, a property
/// whose type is a map.
fn is_map_property(path: &YamlPath) -> bool {
    matches!(
        path.segments(),
        [.., PathSegment::Key(provider), PathSegment::Key(config)]
            if provider == "auth-provider" && config == "config"
    )
}

/// Return true when `path` leads to the value of a key of
/// [`PUBLIC_CONFIG_KEYS`] in `auth-provider.config`.
fn is_public_config_value(path: &YamlPath) -> bool {
    match path.segments() {
        [
            ..,
            PathSegment::Key(provider),
            PathSegment::Key(config),
            PathSegment::Key(key),
        ] => {
            provider == "auth-provider"
                && config == "config"
                && PUBLIC_CONFIG_KEYS.contains(&key.as_str())
        }
        _ => false,
    }
}

/// A secret part of the strict view.
struct ViewSecret {
    path: YamlPath,
    kind: SecretKind,
    text: String,
}

/// Return the non-empty secret parts of the strict view `view`: the user
/// info of the cluster URLs, the secret fields of the users and the secret
/// parts of their exec arguments.
fn view_secrets(view: &Config, patterns: &SecretPatterns) -> Vec<ViewSecret> {
    let mut secrets = Vec::new();
    let mut add = |path: YamlPath, kind: SecretKind, text: &str| {
        if !text.is_empty() {
            secrets.push(ViewSecret {
                path,
                kind,
                text: text.to_owned(),
            });
        }
    };
    for (index, item) in view.clusters.iter().flatten().enumerate() {
        let Some(cluster) = &item.cluster else {
            continue;
        };
        let path = YamlPath::root().key("clusters").index(index).key("cluster");
        if let Some(server) = &cluster.server
            && let Some(range) = server_user_info(server)
        {
            add(
                path.clone().key("server"),
                SecretKind::UrlUserInfo,
                &server[range],
            );
        }
        if let Some(proxy) = &cluster.proxy_url
            && let Some(range) = url_user_info(proxy)
        {
            add(
                path.key("proxy-url"),
                SecretKind::UrlUserInfo,
                &proxy[range],
            );
        }
    }
    for (index, item) in view.users.iter().flatten().enumerate() {
        let Some(user) = &item.user else {
            continue;
        };
        let path = YamlPath::root().key("users").index(index).key("user");
        let fields = [
            ("client-key-data", &user.client_key_data),
            ("token", &user.token),
            ("password", &user.password),
        ];
        for (key, value) in fields {
            if let Some(value) = value {
                add(path.clone().key(key), SecretKind::Field, value.expose());
            }
        }
        if let Some(provider) = &user.auth_provider {
            let config_path = path.clone().key("auth-provider").key("config");
            for (key, value) in provider.config.iter().flatten() {
                add(
                    config_path.clone().key(key.clone()),
                    SecretKind::Field,
                    value.expose(),
                );
            }
        }
        let Some(exec) = &user.exec else {
            continue;
        };
        let exec_path = path.key("exec");
        for (position, variable) in exec.env.iter().flatten().enumerate() {
            if let Some(value) = &variable.value {
                let value_path = exec_path.clone().key("env").index(position).key("value");
                add(value_path, SecretKind::Field, value.expose());
            }
        }
        let args = exec.args.as_deref().unwrap_or_default();
        for secret in secret_args(args, patterns) {
            let arg = &args[secret.index];
            let text = match &secret.part {
                SecretPart::Whole => arg.as_str(),
                SecretPart::Range(range) => &arg[range.clone()],
            };
            let arg_path = exec_path.clone().key("args").index(secret.index);
            add(arg_path, SecretKind::ExecArgument, text);
        }
    }
    secrets
}

/// Return the line of the byte `offset` of `text`, starting at 1.
fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

/// Return `path` as keys and indexes joined with `.`, for messages.
fn path_text(path: &YamlPath) -> String {
    let segments: Vec<String> = path
        .segments()
        .iter()
        .map(|segment| match segment {
            PathSegment::Key(key) => key.clone(),
            PathSegment::Index(index) => index.to_string(),
        })
        .collect();
    segments.join(".")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema;

    const INPUT: &str = include_str!("../../../tests/fixtures/inspect/redact-input.yaml");
    const EXPECTED: &str = include_str!("../../../tests/fixtures/inspect/redact-expected.yaml");

    /// The secret values of `INPUT`.
    const INPUT_SECRETS: [&str; 11] = [
        "alice:fictional-server-pw",
        "bob:fictional-proxy-pw",
        "carol:fictional-bare-pw",
        "fictional-token-value",
        "ZmljdGlvbmFsLWNsaWVudC1rZXk=",
        "fictional-password",
        "fictional-client-id",
        "fictional-id-token",
        "fictional-arg-secret",
        "fictional-next-arg",
        "fictional-env-value",
    ];

    /// Parse `text` and redact it with the built-in patterns.
    fn redact_text(text: &str) -> Result<Redacted, RedactError> {
        let model = Kubeconfig::parse(text).expect("valid fixture");
        redact(&model, &SecretPatterns::default())
    }

    /// Return the schema path of the secret field at `path`, written as
    /// `<Component>.<property>`.
    fn schema_path(path: &YamlPath) -> Option<String> {
        let keys: Vec<&str> = path
            .segments()
            .iter()
            .filter_map(|segment| match segment {
                PathSegment::Key(key) => Some(key.as_str()),
                PathSegment::Index(_) => None,
            })
            .collect();
        match keys.as_slice() {
            ["users", "user", "auth-provider", "config", _] => {
                Some("AuthProviderConfig.config".to_owned())
            }
            ["users", "user", "exec", "env", "value"] => Some("ExecEnvVar.value".to_owned()),
            ["users", "user", property] => Some(format!("AuthInfo.{property}")),
            _ => None,
        }
    }

    #[test]
    fn fixture_holds_a_value_at_every_schema_secret_path() {
        let model = Kubeconfig::parse(INPUT).expect("valid fixture");
        let found = super::super::locations(&model, &SecretPatterns::default());
        for secret_path in schema::secret_paths() {
            assert!(
                found
                    .iter()
                    .any(|location| location.kind == SecretKind::Field
                        && schema_path(&location.path).as_ref() == Some(secret_path)),
                "the fixture has no value at {secret_path}"
            );
        }
        for kind in [SecretKind::ExecArgument, SecretKind::UrlUserInfo] {
            assert!(
                found.iter().any(|location| location.kind == kind),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn every_secret_is_replaced_and_every_other_byte_stays() {
        let model = Kubeconfig::parse(INPUT).expect("valid fixture");
        let redacted = redact(&model, &SecretPatterns::default()).expect("redacted");
        assert_eq!(redacted.text(), EXPECTED);
        assert_eq!(redacted.replaced(), INPUT_SECRETS.len());
        assert_eq!(model.document().render(), INPUT);
        for secret in INPUT_SECRETS {
            assert!(INPUT.contains(secret), "{secret}");
            assert!(!redacted.text().contains(secret), "{secret}");
        }
    }

    #[test]
    fn copy_has_no_new_type_problems_or_extra_fields() {
        let model = Kubeconfig::parse(INPUT).expect("valid fixture");
        let redacted = redact(&model, &SecretPatterns::default()).expect("redacted");
        let copy = Kubeconfig::parse(redacted.text()).expect("copy parses");
        assert_eq!(copy.problems(), model.problems());
        assert_eq!(copy.extras(), model.extras());
        assert_eq!(copy.view().users.as_ref().map(Vec::len), Some(6));
    }

    #[test]
    fn redacting_a_redacted_copy_changes_nothing() {
        let redacted = redact_text(INPUT).expect("redacted");
        let again = redact_text(redacted.text()).expect("redacted again");
        assert_eq!(again.text(), EXPECTED);
        assert_eq!(again.replaced(), 0);
    }

    #[test]
    fn wrong_typed_values_become_placeholders_and_lose_their_type_problem() {
        let text = "users:\n- name: a\n  user:\n    token:\n      nested: fictional-nested\n\
                    \x20   password: 1234\n";
        let model = Kubeconfig::parse(text).expect("valid fixture");
        assert_eq!(model.problems().len(), 2);
        let redacted = redact(&model, &SecretPatterns::default()).expect("redacted");
        assert_eq!(
            redacted.text(),
            "users:\n- name: a\n  user:\n    token: '<redacted>'\n    password: '<redacted>'\n"
        );
        let copy = Kubeconfig::parse(redacted.text()).expect("copy parses");
        assert!(copy.problems().is_empty());
    }

    #[test]
    fn anchor_on_a_secret_value_keeps_its_aliases_valid() {
        let text = "users:\n- name: a\n  user:\n    token: &shared fictional-shared-token\n\
                    \x20   password: *shared\nx-copy: *shared\n";
        let redacted = redact_text(text).expect("redacted");
        assert_eq!(
            redacted.text(),
            "users:\n- name: a\n  user:\n    token: &shared '<redacted>'\n\
             \x20   password: '<redacted>'\nx-copy: *shared\n"
        );
    }

    #[test]
    fn public_oidc_values_that_appear_elsewhere_do_not_refuse() {
        let text = "clusters:\n- name: kubernetes-dev\n  cluster:\n    server: https://issuer.example.invalid\n\
                    users:\n- name: a\n  user:\n    auth-provider:\n      name: oidc\n      config:\n\
                    \x20       client-id: kubernetes\n\
                    \x20       idp-issuer-url: https://issuer.example.invalid\n\
                    \x20       idp-certificate-authority: /etc/fictional/ca.pem\n\
                    \x20       extra-scopes: groups,email\n\
                    # files: /etc/fictional/ca.pem groups,email\n";
        let redacted = redact_text(text).expect("redacted");
        assert_eq!(redacted.replaced(), 4);
        assert!(
            redacted
                .text()
                .contains("        client-id: '<redacted>'\n")
        );
        assert!(redacted.text().contains("- name: kubernetes-dev\n"));
    }

    #[test]
    fn secret_oidc_values_that_appear_elsewhere_still_refuse() {
        for key in [
            "client-secret",
            "id-token",
            "refresh-token",
            "idp-certificate-authority-data",
        ] {
            let text = format!(
                "users:\n- name: a\n  user:\n    auth-provider:\n      name: oidc\n      config:\n\
                 \x20       {key}: fictional-oidc-value\n\
                 # copy: fictional-oidc-value\n"
            );
            assert_eq!(
                redact_text(&text).unwrap_err(),
                RedactError::SecretRemains {
                    place: SecretPlace::Line(8)
                },
                "{key}"
            );
        }
    }

    #[test]
    fn anchor_on_a_secret_collection_moves_to_the_placeholder() {
        for value in [
            "{a: fictional-mapping-secret}",
            "[fictional-sequence-secret]",
        ] {
            let text = format!(
                "users:\n- name: a\n  user:\n    token: &shared {value}\nx-copy: *shared\n"
            );
            let redacted = redact_text(&text).expect("redacted");
            // The alias now names the placeholder, so no secret stays.
            assert_eq!(
                redacted.text(),
                "users:\n- name: a\n  user:\n    token: &shared '<redacted>'\nx-copy: *shared\n",
                "{value}"
            );
        }
    }

    #[test]
    fn tagged_secret_becomes_a_placeholder() {
        let text = "users:\n- name: a\n  user:\n    token: !!str fictional-tagged-token\n";
        let redacted = redact_text(text).expect("redacted");
        assert_eq!(
            redacted.text(),
            "users:\n- name: a\n  user:\n    token: '<redacted>'\n"
        );
    }

    #[test]
    fn secret_through_a_merge_key_is_refused_with_its_path() {
        let text = "x-base: &base {token: short}\n\
                    users:\n- name: a\n  user:\n    <<: *base\n    username: a\n";
        let error = redact_text(text).unwrap_err();
        let path = YamlPath::root()
            .key("users")
            .index(0)
            .key("user")
            .key("token");
        assert_eq!(
            error,
            RedactError::SecretRemains {
                place: SecretPlace::Path(path)
            }
        );
        assert_eq!(
            error.to_string(),
            "a secret value stays at users.0.user.token of the redacted copy"
        );
    }

    #[test]
    fn secret_under_an_anchor_is_refused_with_its_line() {
        let text = "x-shared: &shared fictional-anchored-token\n\
                    users:\n- name: a\n  user:\n    token: *shared\n";
        let error = redact_text(text).unwrap_err();
        assert_eq!(
            error,
            RedactError::SecretRemains {
                place: SecretPlace::Line(1)
            }
        );
    }

    #[test]
    fn secret_in_a_comment_is_refused_with_its_line_and_no_value() {
        let text = "users:\n- name: a\n  user:\n    token: fictional-token-MARKER\n\
                    # old token: fictional-token-MARKER\n";
        let error = redact_text(text).unwrap_err();
        assert_eq!(
            error,
            RedactError::SecretRemains {
                place: SecretPlace::Line(5)
            }
        );
        assert!(!error.to_string().contains("MARKER"), "{error}");
        assert!(!format!("{error:?}").contains("MARKER"), "{error:?}");
    }

    #[test]
    fn short_secret_in_a_comment_is_not_refused() {
        let text = "users:\n- name: a\n  user:\n    token: short # short\n";
        let redacted = redact_text(text).expect("redacted");
        assert_eq!(
            redacted.text(),
            "users:\n- name: a\n  user:\n    token: '<redacted>' # short\n"
        );
    }

    #[test]
    fn empty_values_stay_empty() {
        let text = "users:\n- name: a\n  user:\n    token: ''\n    password:\n";
        let redacted = redact_text(text).expect("redacted");
        assert_eq!(redacted.text(), text);
        assert_eq!(redacted.replaced(), 0);
    }

    #[test]
    fn config_key_that_is_not_a_string_is_refused_and_adds_no_key() {
        let text =
            "users:\n- name: a\n  user:\n    auth-provider:\n      config:\n        1: abc\n";
        let model = Kubeconfig::parse(text).expect("valid fixture");
        let error = redact(&model, &SecretPatterns::default()).unwrap_err();
        let path = YamlPath::root()
            .key("users")
            .index(0)
            .key("user")
            .key("auth-provider")
            .key("config")
            .key("1");
        assert_eq!(error, RedactError::CannotReplace { path });
        assert_eq!(model.document().render(), text);
        assert!(!error.to_string().contains("abc"), "{error}");
    }

    /// Return the path written as `users.0.user.token`.
    fn path(text: &str) -> YamlPath {
        text.split('.')
            .fold(YamlPath::root(), |path, segment| match segment.parse() {
                Ok(index) => path.index(index),
                Err(_) => path.key(segment),
            })
    }

    #[test]
    fn config_that_is_not_a_plain_mapping_is_refused_with_its_path() {
        let cases = [
            "x-oidc: &oidc\n  client-id: kubernetes\n  idp-issuer-url: https://issuer.example.invalid\n\
             users:\n- name: a\n  user:\n    auth-provider:\n      name: oidc\n      config: *oidc\n\
             - name: b\n  user:\n    auth-provider:\n      name: oidc\n      config: *oidc\n",
            "users:\n- name: a\n  user:\n    auth-provider:\n      name: oidc\n      config: !!map {id-token: abc}\n",
            "users:\n- name: a\n  user:\n    auth-provider:\n      name: oidc\n      config: [abc]\n",
        ];
        for text in cases {
            assert_eq!(
                redact_text(text).unwrap_err(),
                RedactError::CannotReplace {
                    path: path("users.0.user.auth-provider.config")
                },
                "{text}"
            );
        }
    }

    #[test]
    fn merge_key_in_config_is_refused_with_the_path_of_the_merged_value() {
        let text = "x-base: &base {id-token: fictional-merged-idtoken}\n\
                    users:\n- name: a\n  user:\n    auth-provider:\n      name: oidc\n      config:\n\
                    \x20       <<: *base\n        client-id: kube\n";
        assert_eq!(
            redact_text(text).unwrap_err(),
            RedactError::SecretRemains {
                place: SecretPlace::Path(path("users.0.user.auth-provider.config.id-token"))
            }
        );
    }

    #[test]
    fn encoded_secret_under_an_anchor_is_refused_with_its_line() {
        let cases = [
            ("x-shared: &s 'it''s-a-fictional-pass'\n", "password", 1),
            (
                "x-shared: &s \"fictional\\\"quoted\\\"pass\"\n",
                "password",
                1,
            ),
            (
                "x-shared: &s \"fictional-anch\\u006Fred-token\"\n",
                "token",
                1,
            ),
            (
                "x-shared: &s >-\n  correct horse\n  battery staple\n",
                "password",
                2,
            ),
        ];
        for (anchor, field, line) in cases {
            let text = format!("{anchor}users:\n- name: a\n  user:\n    {field}: *s\n");
            assert_eq!(
                redact_text(&text).unwrap_err(),
                RedactError::SecretRemains {
                    place: SecretPlace::Line(line)
                },
                "{text}"
            );
        }
    }

    #[test]
    fn non_scalar_argument_after_a_secret_flag_is_replaced() {
        let text = "users:\n- name: a\n  user:\n    exec:\n      args:\n      - --token\n\
                    \x20     - {nested: fictional-arg-map}\n      - --password\n      - 12345678901\n";
        let redacted = redact_text(text).expect("redacted");
        assert_eq!(
            redacted.text(),
            "users:\n- name: a\n  user:\n    exec:\n      args:\n      - --token\n\
             \x20     - '<redacted>'\n      - --password\n      - '<redacted>'\n"
        );
    }

    /// Return the result of redacting a token that a comment repeats.
    fn redact_with_comment(token: &str) -> Result<Redacted, RedactError> {
        redact_text(&format!(
            "users:\n- name: a\n  user:\n    token: {token}\n# {token}\n"
        ))
    }

    #[test]
    fn text_check_starts_at_eight_characters() {
        let in_line_5 = Err(RedactError::SecretRemains {
            place: SecretPlace::Line(5),
        });
        assert!(redact_with_comment("abcdefg").is_ok());
        assert_eq!(redact_with_comment("abcdefgh"), in_line_5);
        // Seven and eight Cyrillic characters: more than eight bytes each.
        let seven = "\u{0436}\u{0430}\u{0431}\u{0430}\u{043a}\u{0430}\u{0440}";
        assert!(redact_with_comment(seven).is_ok());
        assert_eq!(redact_with_comment(&format!("{seven}\u{044c}")), in_line_5);
    }

    #[test]
    fn wrong_typed_secret_in_a_comment_is_refused() {
        let text = "users:\n- name: a\n  user:\n    password: 12345678901\n# 12345678901\n";
        assert_eq!(
            redact_text(text).unwrap_err(),
            RedactError::SecretRemains {
                place: SecretPlace::Line(5)
            }
        );
    }

    #[test]
    fn view_check_finds_secrets_that_come_through_aliases_and_merges() {
        let user = "users:\n- name: a\n  user:\n";
        let cases = [
            (
                "x-c: &c {server: 'https://u:pw@api.example.invalid'}\nclusters:\n- name: a\n  cluster: *c\n"
                    .to_owned(),
                "clusters.0.cluster.server",
            ),
            (
                "x-c: &c {proxy-url: 'http://u:pw@proxy.example.invalid'}\nclusters:\n- name: a\n  cluster: *c\n"
                    .to_owned(),
                "clusters.0.cluster.proxy-url",
            ),
            (
                format!("x-u: &u {{client-key-data: Zm9v}}\n{user}    <<: *u\n"),
                "users.0.user.client-key-data",
            ),
            (
                format!("x-u: &u {{password: pw}}\n{user}    <<: *u\n"),
                "users.0.user.password",
            ),
            (
                format!(
                    "x-p: &p {{name: oidc, config: {{id-token: t}}}}\n{user}    auth-provider: *p\n"
                ),
                "users.0.user.auth-provider.config.id-token",
            ),
            (
                format!("x-e: &e [{{name: A, value: v}}]\n{user}    exec: {{command: x, env: *e}}\n"),
                "users.0.user.exec.env.0.value",
            ),
            (
                format!("x-a: &a [--token=t]\n{user}    exec: {{command: x, args: *a}}\n"),
                "users.0.user.exec.args.0",
            ),
        ];
        for (text, secret_path) in cases {
            assert_eq!(
                redact_text(&text).unwrap_err(),
                RedactError::SecretRemains {
                    place: SecretPlace::Path(path(secret_path))
                },
                "{text}"
            );
        }
    }

    #[test]
    fn caller_patterns_select_the_arguments() {
        let text = "users:\n- name: a\n  user:\n    exec: {args: [--region, eu-1, --token=abc]}\n";
        let model = Kubeconfig::parse(text).expect("valid fixture");
        let patterns = SecretPatterns::new(&["*region*"]).expect("valid pattern");
        let redacted = redact(&model, &patterns).expect("redacted");
        assert_eq!(
            redacted.text(),
            "users:\n- name: a\n  user:\n    exec: {args: [--region, '<redacted>', --token=abc]}\n"
        );
    }

    #[test]
    fn placeholders_are_recognized() {
        assert!(is_placeholder("<redacted>"));
        assert!(is_placeholder("PHJlZGFjdGVkPg=="));
        assert!(is_placeholder("http://redacted@proxy.example.invalid:3128"));
        assert!(is_placeholder("redacted@127.0.0.1:18089"));
        assert!(!is_placeholder("redacted"));
        assert!(!is_placeholder("http://alice@proxy.example.invalid"));
        assert!(!is_placeholder("--token=<redacted>"));
        assert!(!is_placeholder(""));
    }

    #[test]
    fn debug_of_a_copy_shows_only_lengths() {
        let text = "users:\n- name: a\n  user:\n    token: fictional-MARKER\n# note-MARKER\n";
        let redacted = redact_text(text).expect("redacted");
        let output = format!("{redacted:?}");
        assert!(!output.contains("MARKER"), "{output}");
        assert_eq!(
            output,
            format!("Redacted {{ len: {}, replaced: 1 }}", redacted.text().len())
        );
    }
}
