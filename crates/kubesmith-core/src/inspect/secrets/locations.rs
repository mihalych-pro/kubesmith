//! The places of the secret values in a kubeconfig document.

use crate::model::{Kubeconfig, Secret};
use crate::schema;
use crate::yaml::{NodeKind, Scalar, YamlDocument, YamlPath};

use std::ops::Range;

use super::patterns::secret_parts;
use super::{SecretPart, SecretPatterns, server_user_info, url_user_info};

/// The schema properties that are maps. Each value of such a map is a
/// separate secret.
const MAP_PROPERTIES: [&str; 1] = ["AuthProviderConfig.config"];

/// A function that finds the user info of a URL.
type UserInfoScan = fn(&str) -> Option<Range<usize>>;

/// The merge key of YAML.
const MERGE_KEY: &str = "<<";

/// The keys of a cluster that hold a URL, each with the scan of its user
/// info.
const URL_KEYS: [(&str, UserInfoScan); 2] =
    [("server", server_user_info), ("proxy-url", url_user_info)];

/// The kind of a secret value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    /// A field that the schema marks as secret.
    Field,
    /// A secret part of an exec argument.
    ExecArgument,
    /// The user info of a URL.
    UrlUserInfo,
}

/// One secret value of a document.
///
/// `Debug` shows no secret: the path holds keys and indexes only, and the
/// value is a [`Secret`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretLocation {
    /// The path of the value in the document.
    pub path: YamlPath,
    /// The kind of the secret.
    pub kind: SecretKind,
    /// The secret part of the value.
    pub part: SecretPart,
    /// The text of the secret part. It is `None` when the value is not a
    /// scalar, for example a mapping, a sequence or an alias.
    pub value: Option<Secret>,
}

/// Return every secret value of `config` with its path, in this order: the
/// URLs of the clusters, then per user the schema fields and the exec
/// arguments.
///
/// The function reads the document, not the typed view, so a value of the
/// wrong type at a secret path is listed too. It does not follow aliases or
/// merge keys. An empty value is not listed. `patterns` select the secret
/// exec arguments.
pub fn locations(config: &Kubeconfig, patterns: &SecretPatterns) -> Vec<SecretLocation> {
    locations_with_user_review(config, patterns, &[])
}

/// Find locations with trusted user positions for this exact revision.
pub fn locations_with_user_review(
    config: &Kubeconfig,
    patterns: &SecretPatterns,
    reviewed_users: &[usize],
) -> Vec<SecretLocation> {
    let document = config.document();
    let mut found = Vec::new();
    for cluster in items(document, YamlPath::root().key("clusters")) {
        let cluster = cluster.key("cluster");
        for (key, scan) in URL_KEYS {
            found.extend(url_location(document, cluster.clone().key(key), scan));
        }
    }
    for (index, user) in items(document, YamlPath::root().key("users"))
        .into_iter()
        .enumerate()
    {
        let user = user.key("user");
        schema_fields(document, "AuthInfo", &user, &mut found);
        schema_fields(
            document,
            "AuthProviderConfig",
            &user.clone().key("auth-provider"),
            &mut found,
        );
        let exec = user.key("exec");
        for variable in items(document, exec.clone().key("env")) {
            schema_fields(document, "ExecEnvVar", &variable, &mut found);
        }
        let args = exec.key("args");
        let reviewed = reviewed_users.contains(&index);
        let manual = crate::user_editor::secret_arguments(config, index, reviewed);
        if let Some(manual) = manual {
            found.extend(arg_locations(document, args, patterns, &manual));
        } else {
            found.extend(all_arguments(document, args));
        }
    }
    found
}

/// Return the paths of the items of the sequence at `path`. A node of
/// another kind has no items.
fn items(document: &YamlDocument, path: YamlPath) -> Vec<YamlPath> {
    if document.node_kind(&path) != Some(NodeKind::Sequence) {
        return Vec::new();
    }
    let count = document.child_count(&path).unwrap_or(0);
    (0..count).map(|index| path.clone().index(index)).collect()
}

/// Add the secret values of the mapping at `path` to `found`. The secret
/// properties of `component` come from the schema.
fn schema_fields(
    document: &YamlDocument,
    component: &str,
    path: &YamlPath,
    found: &mut Vec<SecretLocation>,
) {
    if document.node_kind(path) != Some(NodeKind::Mapping) {
        return;
    }
    for secret_path in schema::secret_paths() {
        let Some(property) = secret_path
            .strip_prefix(component)
            .and_then(|rest| rest.strip_prefix('.'))
        else {
            continue;
        };
        let value = path.clone().key(property);
        let is_map = MAP_PROPERTIES.contains(&secret_path.as_str());
        match document.keys(&value) {
            Some(keys) if is_map => {
                // A merge key is no entry of the map.
                for key in keys.iter().filter(|key| *key != MERGE_KEY) {
                    found.extend(field_location(document, &value, key));
                }
            }
            _ => found.extend(field_location(document, path, property)),
        }
    }
}

/// Return the location of the whole value of `key` in the mapping at
/// `parent`, or `None` when the value is missing, null or empty.
fn field_location(document: &YamlDocument, parent: &YamlPath, key: &str) -> Option<SecretLocation> {
    let path = parent.clone().key(key);
    let value = match document.node_kind(&path) {
        Some(NodeKind::Scalar) => {
            let text = scalar_text(document.scalar(&path)?);
            if text.is_empty() {
                return None;
            }
            Some(Secret::new(text))
        }
        Some(NodeKind::Mapping | NodeKind::Sequence) => {
            if document.child_count(&path) == Some(0) {
                return None;
            }
            None
        }
        // An alias or a tagged node: the path does not go through it.
        None if has_key(document, parent, key) => None,
        None => return None,
    };
    Some(SecretLocation {
        path,
        kind: SecretKind::Field,
        part: SecretPart::Whole,
        value,
    })
}

/// Return the location of the user info that `scan` finds in the URL at
/// `path`.
fn url_location(
    document: &YamlDocument,
    path: YamlPath,
    scan: UserInfoScan,
) -> Option<SecretLocation> {
    let Some(Scalar::String(url)) = document.scalar(&path) else {
        return None;
    };
    let range = scan(&url)?;
    let value = Secret::new(&url[range.clone()]);
    Some(SecretLocation {
        path,
        kind: SecretKind::UrlUserInfo,
        part: SecretPart::Range(range),
        value: Some(value),
    })
}

fn all_arguments(document: &YamlDocument, path: YamlPath) -> Vec<SecretLocation> {
    if document.node_kind(&path) != Some(NodeKind::Sequence) {
        return vec![SecretLocation {
            path,
            kind: SecretKind::ExecArgument,
            value: None,
            part: SecretPart::Whole,
        }];
    }
    items(document, path)
        .into_iter()
        .filter_map(|path| {
            let value = document.scalar(&path).map(scalar_text);
            if value.as_deref() == Some("") {
                return None;
            }
            Some(SecretLocation {
                path,
                kind: SecretKind::ExecArgument,
                value: value.map(Secret::new),
                part: SecretPart::Whole,
            })
        })
        .collect()
}

/// Return the locations of the secret parts of the exec arguments at
/// `path`. A null item is an empty argument. An item that is not a scalar
/// is listed without value when it follows a matching flag.
fn arg_locations(
    document: &YamlDocument,
    path: YamlPath,
    patterns: &SecretPatterns,
    manual: &[usize],
) -> Vec<SecretLocation> {
    let paths = items(document, path);
    let args: Vec<Option<String>> = paths
        .iter()
        .map(|item| match document.node_kind(item) {
            Some(NodeKind::Scalar) => {
                Some(document.scalar(item).map(scalar_text).unwrap_or_default())
            }
            _ => None,
        })
        .collect();
    let mut automatic = secret_parts(args.iter().map(Option::as_deref), patterns)
        .into_iter()
        .peekable();
    args.iter()
        .enumerate()
        .filter_map(|(index, arg)| {
            let automatic = automatic
                .next_if(|item| item.index == index)
                .map(|item| item.part);
            let part = automatic.or_else(|| {
                manual
                    .binary_search(&index)
                    .is_ok()
                    .then_some(SecretPart::Whole)
            })?;
            if arg.as_deref() == Some("") {
                return None;
            }
            let value = arg.as_deref().map(|arg| match &part {
                SecretPart::Whole => Secret::new(arg),
                SecretPart::Range(range) => Secret::new(&arg[range.clone()]),
            });
            Some(SecretLocation {
                path: paths[index].clone(),
                kind: SecretKind::ExecArgument,
                value,
                part,
            })
        })
        .collect()
}

/// Return true when the mapping at `parent` has the key `key`.
fn has_key(document: &YamlDocument, parent: &YamlPath, key: &str) -> bool {
    document
        .keys(parent)
        .is_some_and(|keys| keys.iter().any(|existing| existing == key))
}

/// Return the text of a scalar.
fn scalar_text(scalar: Scalar) -> String {
    match scalar {
        Scalar::String(text) => text,
        Scalar::Bool(flag) => flag.to_string(),
        Scalar::Integer(number) => number.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Return the locations of `text` with the built-in patterns.
    fn find(text: &str) -> Vec<SecretLocation> {
        let model = Kubeconfig::parse(text).expect("valid fixture");
        locations(&model, &SecretPatterns::default())
    }

    /// Return a path of keys and indexes, written as `users.0.user.token`.
    fn path(text: &str) -> YamlPath {
        text.split('.')
            .fold(YamlPath::root(), |path, segment| match segment.parse() {
                Ok(index) => path.index(index),
                Err(_) => path.key(segment),
            })
    }

    /// Return the path, the kind and the exposed value of each location.
    fn summary(found: &[SecretLocation]) -> Vec<(YamlPath, SecretKind, Option<&str>)> {
        found
            .iter()
            .map(|location| {
                let value = location.value.as_ref().map(Secret::expose);
                (location.path.clone(), location.kind, value)
            })
            .collect()
    }

    #[test]
    fn token_is_listed_with_its_path_and_value() {
        let found = find("users:\n- name: a\n  user:\n    token: fictional-token\n");
        assert_eq!(
            found,
            [SecretLocation {
                path: path("users.0.user.token"),
                kind: SecretKind::Field,
                part: SecretPart::Whole,
                value: Some(Secret::new("fictional-token")),
            }]
        );
    }

    #[test]
    fn wrong_typed_values_at_secret_paths_are_listed() {
        let text = "users:\n\
                    - name: a\n  user:\n    token: 123\n\
                    - name: b\n  user:\n    token: [x, y]\n\
                    - name: c\n  user:\n    password: true\n\
                    - name: d\n  user:\n    auth-provider:\n      config: plain-text\n";
        let found = find(text);
        assert_eq!(
            summary(&found),
            [
                (path("users.0.user.token"), SecretKind::Field, Some("123")),
                (path("users.1.user.token"), SecretKind::Field, None),
                (
                    path("users.2.user.password"),
                    SecretKind::Field,
                    Some("true")
                ),
                (
                    path("users.3.user.auth-provider.config"),
                    SecretKind::Field,
                    Some("plain-text")
                ),
            ]
        );
        assert!(
            found
                .iter()
                .all(|location| location.part == SecretPart::Whole)
        );
    }

    #[test]
    fn mappings_at_secret_paths_are_listed_without_value() {
        let text = "users:\n- name: a\n  user:\n    token: {a: fictional-token}\n\
                    \x20   password: {b: fictional-password}\n\
                    \x20   exec: {env: [{name: A, value: {c: fictional-env}}]}\n";
        assert_eq!(
            summary(&find(text)),
            [
                (path("users.0.user.password"), SecretKind::Field, None),
                (path("users.0.user.token"), SecretKind::Field, None),
                (
                    path("users.0.user.exec.env.0.value"),
                    SecretKind::Field,
                    None
                ),
            ]
        );
    }

    #[test]
    fn non_scalar_arguments_keep_the_paths_of_later_arguments() {
        let text = "users:\n- name: a\n  user:\n    exec: {args: [{a: b}, [c], --token, xyz]}\n";
        assert_eq!(
            summary(&find(text)),
            [(
                path("users.0.user.exec.args.3"),
                SecretKind::ExecArgument,
                Some("xyz")
            )]
        );
    }

    #[test]
    fn non_scalar_argument_after_a_secret_flag_is_listed_without_value() {
        let text = "users:\n- name: a\n  user:\n    exec:\n      args:\n      - --token\n\
                    \x20     - {nested: fictional-arg-map}\n      - --password\n      - 12345678901\n\
                    \x20     - --api-key\n      - [x]\n      - --secret\n      -\n      - --key\n      - []\n";
        assert_eq!(
            summary(&find(text)),
            [
                (
                    path("users.0.user.exec.args.1"),
                    SecretKind::ExecArgument,
                    None
                ),
                (
                    path("users.0.user.exec.args.3"),
                    SecretKind::ExecArgument,
                    Some("12345678901")
                ),
                (
                    path("users.0.user.exec.args.5"),
                    SecretKind::ExecArgument,
                    None
                ),
                (
                    path("users.0.user.exec.args.9"),
                    SecretKind::ExecArgument,
                    None
                ),
            ]
        );
    }

    #[test]
    fn empty_values_are_not_listed() {
        let text = "users:\n\
                    - name: a\n  user:\n    token: \"\"\n    password:\n    client-key-data: []\n\
                    \x20   auth-provider: {config: {}}\n\
                    \x20   exec: {args: [--token, \"\"], env: [{name: A, value: ''}]}\n\
                    clusters:\n- name: c\n  cluster: {server: 'https://@api.example.invalid'}\n";
        assert_eq!(find(text), []);
    }

    #[test]
    fn alias_at_a_secret_path_is_listed_without_value() {
        let text = "x-shared: &shared fictional-token\n\
                    users:\n- name: a\n  user:\n    token: *shared\n";
        assert_eq!(
            summary(&find(text)),
            [(path("users.0.user.token"), SecretKind::Field, None)]
        );
    }

    #[test]
    fn merge_keys_are_not_followed() {
        let text = "users:\n\
                    - name: a\n  user: &base\n    token: fictional-token\n\
                    - name: b\n  user:\n    <<: *base\n    username: b\n";
        assert_eq!(
            summary(&find(text)),
            [(
                path("users.0.user.token"),
                SecretKind::Field,
                Some("fictional-token")
            )]
        );
    }

    #[test]
    fn every_auth_provider_config_value_is_listed() {
        let text = "users:\n- name: a\n  user:\n    auth-provider:\n      name: oidc\n      config:\n\
                    \x20       idp-issuer-url: https://issuer.example.invalid\n\
                    \x20       id-token: fictional-id-token\n        empty: ''\n";
        assert_eq!(
            summary(&find(text)),
            [
                (
                    path("users.0.user.auth-provider.config.idp-issuer-url"),
                    SecretKind::Field,
                    Some("https://issuer.example.invalid")
                ),
                (
                    path("users.0.user.auth-provider.config.id-token"),
                    SecretKind::Field,
                    Some("fictional-id-token")
                ),
            ]
        );
    }

    #[test]
    fn exec_env_values_and_secret_arguments_are_listed() {
        let text = "users:\n- name: a\n  user:\n    exec:\n      command: kubectl\n      args:\n\
                    \x20     - oidc-login\n      - get-token\n      - --oidc-client-secret=abc\n\
                    \x20     - --token\n      - xyz\n      - --cluster-name\n      - dev\n\
                    \x20     env:\n      - name: API_KEY\n        value: fictional-env\n";
        let found = find(text);
        assert_eq!(
            summary(&found),
            [
                (
                    path("users.0.user.exec.env.0.value"),
                    SecretKind::Field,
                    Some("fictional-env")
                ),
                (
                    path("users.0.user.exec.args.2"),
                    SecretKind::ExecArgument,
                    Some("abc")
                ),
                (
                    path("users.0.user.exec.args.4"),
                    SecretKind::ExecArgument,
                    Some("xyz")
                ),
            ]
        );
        assert_eq!(found[1].part, SecretPart::Range(21..24));
        assert_eq!(found[2].part, SecretPart::Whole);
    }

    #[test]
    fn caller_patterns_select_the_arguments() {
        let text = "users:\n- name: a\n  user:\n    exec: {args: [--region, eu-1, --token=abc]}\n";
        let model = Kubeconfig::parse(text).expect("valid fixture");
        let patterns = SecretPatterns::new(&["*region*"]).expect("valid pattern");
        assert_eq!(
            summary(&locations(&model, &patterns)),
            [(
                path("users.0.user.exec.args.1"),
                SecretKind::ExecArgument,
                Some("eu-1")
            )]
        );
    }

    #[test]
    fn user_info_of_server_and_proxy_url_is_listed() {
        let text = "clusters:\n\
                    - name: a\n  cluster:\n    server: https://alice@api.example.invalid\n\
                    \x20   proxy-url: http://bob:pw@proxy.example.invalid:3128\n\
                    - name: b\n  cluster:\n    server: https://api.example.invalid/a@b\n";
        let found = find(text);
        assert_eq!(
            summary(&found),
            [
                (
                    path("clusters.0.cluster.server"),
                    SecretKind::UrlUserInfo,
                    Some("alice")
                ),
                (
                    path("clusters.0.cluster.proxy-url"),
                    SecretKind::UrlUserInfo,
                    Some("bob:pw")
                ),
            ]
        );
        assert_eq!(found[1].part, SecretPart::Range(7..13));
    }

    #[test]
    fn user_info_of_a_server_without_a_scheme_is_listed() {
        let text = "clusters:\n\
                    - name: a\n  cluster:\n    server: alice:fictional-pw@127.0.0.1:18089\n\
                    \x20   proxy-url: bob:pw@proxy.example.invalid:3128\n\
                    - name: b\n  cluster:\n    server: carol@host.invalid:6443\n";
        let found = find(text);
        assert_eq!(
            summary(&found),
            [
                (
                    path("clusters.0.cluster.server"),
                    SecretKind::UrlUserInfo,
                    Some("alice:fictional-pw")
                ),
                (
                    path("clusters.1.cluster.server"),
                    SecretKind::UrlUserInfo,
                    Some("carol")
                ),
            ]
        );
        assert_eq!(found[0].part, SecretPart::Range(0..18));
    }

    #[test]
    fn lists_of_the_wrong_kind_give_no_locations() {
        assert_eq!(find("users: {a: {user: {token: x}}}\nclusters: text\n"), []);
        assert_eq!(find("users:\n- name: a\n  user: text\n"), []);
        assert_eq!(find(""), []);
    }

    #[test]
    fn secret_field_of_each_component_is_found() {
        // A fixture line for each secret field, and the path of its value in
        // the document.
        let fixtures = [
            (
                "AuthInfo.client-key-data",
                "    client-key-data: c2VjcmV0LWtleQ==\n",
                "users.0.user.client-key-data",
            ),
            (
                "AuthInfo.password",
                "    password: fictional-password\n",
                "users.0.user.password",
            ),
            (
                "AuthInfo.token",
                "    token: fictional-token\n",
                "users.0.user.token",
            ),
            (
                "AuthProviderConfig.config",
                "    auth-provider: {name: oidc, config: {id-token: fictional-id}}\n",
                "users.0.user.auth-provider.config.id-token",
            ),
            (
                "ExecEnvVar.value",
                "    exec: {command: x, env: [{name: A, value: fictional-env}]}\n",
                "users.0.user.exec.env.0.value",
            ),
        ];
        for (name, line, value_path) in fixtures {
            let text = format!("users:\n- name: a\n  user:\n{line}");
            let found = find(&text);
            assert_eq!(found.len(), 1, "{name}");
            assert_eq!(found[0].path, path(value_path), "{name}");
            assert_eq!(found[0].kind, SecretKind::Field, "{name}");
        }
    }

    #[test]
    fn debug_of_a_location_hides_the_value() {
        let found = find("users:\n- name: a\n  user:\n    token: fictional-MARKER\n");
        let output = format!("{found:?}");
        assert!(!output.contains("MARKER"), "{output}");
        assert!(output.contains("token"), "{output}");
    }
}
