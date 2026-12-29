//! The known JWT claims and their localized texts (the text area `jwt-claims`).

use crate::i18n::{self, Language};

/// The name of the text area of the claim texts.
pub const AREA: &str = "jwt-claims";

/// The field of a claim entry that holds its short title.
pub(crate) const TITLE_FIELD: &str = "title";

/// The field of a claim entry that holds its explanation.
pub(crate) const DESCRIPTION_FIELD: &str = "description";

/// The claims that have a title and an explanation in every language: the registered claims
/// of RFC 7519, common OpenID Connect claims, `groups` and the Kubernetes service account
/// claims.
pub const KNOWN_CLAIMS: [&str; 20] = [
    "iss",
    "sub",
    "aud",
    "exp",
    "nbf",
    "iat",
    "jti",
    "azp",
    "auth_time",
    "nonce",
    "name",
    "preferred_username",
    "email",
    "email_verified",
    "groups",
    "kubernetes.io",
    "kubernetes.io/serviceaccount/namespace",
    "kubernetes.io/serviceaccount/service-account.name",
    "kubernetes.io/serviceaccount/service-account.uid",
    "kubernetes.io/serviceaccount/secret.name",
];

/// The title and the explanation of a known claim in one language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimText {
    pub title: &'static str,
    pub description: &'static str,
}

/// Return the text of the claim `name` in `language`.
///
/// When `language` has no complete entry, the function returns the English text. It returns
/// `None` for a claim that is not known.
pub fn claim_text(name: &str, language: Language) -> Option<ClaimText> {
    let entry = i18n::text(AREA, name, language)?;
    Some(ClaimText {
        title: entry.field(TITLE_FIELD).unwrap_or_default(),
        description: entry.field(DESCRIPTION_FIELD).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_text_reads_the_entry_of_the_given_language() {
        for language in Language::ALL {
            let entry = i18n::text(AREA, "iss", language).unwrap();
            let expected = ClaimText {
                title: entry.field(TITLE_FIELD).unwrap(),
                description: entry.field(DESCRIPTION_FIELD).unwrap(),
            };
            assert_eq!(claim_text("iss", language), Some(expected), "{language}");
        }
    }
}
