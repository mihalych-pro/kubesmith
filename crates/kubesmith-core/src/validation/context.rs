//! The rules of one context (client-go `validation.go` `validateContext`, lines 350-376).

use super::document::extension_duplicates;
use super::{Code, Diagnostic, name_of};
use crate::model::{Config, Context, NamedContext};
use crate::yaml::YamlPath;

/// The maximum length of a DNS-1123 label (apimachinery `validation.go` line 155).
const DNS1123_LABEL_MAX_LENGTH: usize = 63;

/// Return the diagnostics of the context at `index` of `config`.
pub(super) fn diagnostics(index: usize, item: &NamedContext, config: &Config) -> Vec<Diagnostic> {
    let entry = YamlPath::root().key("contexts").index(index);
    let at = entry.clone().key("context");
    let name = name_of(&item.name);
    let default = Context::default();
    let context = item.context.as_ref().unwrap_or(&default);
    let mut found = extension_duplicates(&at.clone().key("extensions"), &context.extensions);

    if name.is_empty() {
        found.push(Diagnostic::new(
            Code::ContextNameEmpty,
            entry.clone().key("name"),
        ));
    }
    let user = name_of(&context.user);
    let user_path = at.clone().key("user");
    if user.is_empty() {
        found.push(Diagnostic::new(Code::ContextUserMissing, user_path).arg("context", name));
    } else if !has_entry(config.users.iter().flatten().map(|item| &item.name), user) {
        found.push(
            Diagnostic::new(Code::ContextUserNotFound, user_path)
                .arg("context", name)
                .arg("user", user),
        );
    }
    let cluster = name_of(&context.cluster);
    let cluster_path = at.clone().key("cluster");
    if cluster.is_empty() {
        found.push(Diagnostic::new(Code::ContextClusterMissing, cluster_path).arg("context", name));
    } else if !has_entry(
        config.clusters.iter().flatten().map(|item| &item.name),
        cluster,
    ) {
        found.push(
            Diagnostic::new(Code::ContextClusterNotFound, cluster_path)
                .arg("context", name)
                .arg("cluster", cluster),
        );
    }
    let namespace = name_of(&context.namespace);
    if !namespace.is_empty() && !is_dns1123_label(namespace) {
        found.push(
            Diagnostic::new(Code::ContextNamespaceInvalid, at.key("namespace"))
                .arg("context", name)
                .arg("namespace", namespace),
        );
    }
    found
}

/// Return true when one of `names` is `name`.
fn has_entry<'a>(mut names: impl Iterator<Item = &'a Option<String>>, name: &str) -> bool {
    names.any(|candidate| name_of(candidate) == name)
}

/// Return true when `value` is a DNS-1123 label: at most 63 characters of `[a-z0-9-]` that start
/// and end with a letter or a digit (apimachinery `validation.go` lines 155-182).
pub(crate) fn is_dns1123_label(value: &str) -> bool {
    let bytes = value.as_bytes();
    let is_alphanumeric = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    !bytes.is_empty()
        && bytes.len() <= DNS1123_LABEL_MAX_LENGTH
        && bytes
            .iter()
            .all(|byte| is_alphanumeric(byte) || *byte == b'-')
        && bytes.first().is_some_and(is_alphanumeric)
        && bytes.last().is_some_and(is_alphanumeric)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns1123_labels_follow_apimachinery() {
        for valid in ["a", "team-a", "0", "a-0-b", &"a".repeat(63)] {
            assert!(is_dns1123_label(valid), "{valid}");
        }
        for invalid in [
            "",
            "Team",
            "team_a",
            "-a",
            "a-",
            "a.b",
            &"a".repeat(64),
            "ä",
        ] {
            assert!(!is_dns1123_label(invalid), "{invalid}");
        }
    }
}
