//! The secret values of a kubeconfig: schema fields, exec arguments and the
//! user info of URLs, and a copy of a kubeconfig without them.
//!
//! ```
//! use kubesmith_core::inspect::secrets::{self, SecretKind, SecretPatterns};
//! use kubesmith_core::model::Kubeconfig;
//!
//! let text = "users:\n- name: dev\n  user:\n    token: fictional-token\n";
//! let model = Kubeconfig::parse(text).unwrap();
//! let found = secrets::locations(&model, &SecretPatterns::default());
//! assert_eq!(found.len(), 1);
//! assert_eq!(found[0].kind, SecretKind::Field);
//! ```

mod locations;
mod patterns;
pub(crate) use patterns::secret_parts;
mod redact;
mod url;

use std::borrow::Cow;
use std::ops::Range;

pub use locations::{SecretKind, SecretLocation, locations, locations_with_user_review};
pub use patterns::{ArgSecret, DEFAULT_ARG_PATTERNS, PatternError, SecretPatterns, secret_args};
pub use redact::{
    DATA_PLACEHOLDER, PLACEHOLDER, RedactError, Redacted, SecretPlace, USER_INFO_PLACEHOLDER,
    is_placeholder, redact, redact_with_user_review,
};
pub use url::{server_user_info, url_user_info};

/// The text that `Debug` output shows in place of a secret part.
const MASK: &str = "<masked>";

/// The part of a value that is secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretPart {
    /// The whole value.
    Whole,
    /// The bytes of the range in the text of the value.
    Range(Range<usize>),
}

/// Return `url` with `<masked>` in place of the user info that
/// [`url_user_info`] finds.
pub(crate) fn mask_url(url: &str) -> Cow<'_, str> {
    mask_range(url, url_user_info(url))
}

/// Return the cluster `server` URL `server` with `<masked>` in place of the
/// user info that [`server_user_info`] finds.
pub(crate) fn mask_server(server: &str) -> Cow<'_, str> {
    mask_range(server, server_user_info(server))
}

/// Return `text` with `<masked>` in place of the bytes of `range`.
fn mask_range(text: &str, range: Option<Range<usize>>) -> Cow<'_, str> {
    match range {
        Some(range) => Cow::Owned(replace_range(text, range, MASK)),
        None => Cow::Borrowed(text),
    }
}

/// Return `text` with `replacement` in place of the bytes of `range`.
fn replace_range(text: &str, range: Range<usize>, replacement: &str) -> String {
    let mut result = String::with_capacity(text.len() - range.len() + replacement.len());
    result.push_str(&text[..range.start]);
    result.push_str(replacement);
    result.push_str(&text[range.end..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_url_replaces_only_the_user_info() {
        assert_eq!(
            mask_url("http://bob:MARKER@proxy.example.invalid:3128/a@b"),
            "http://<masked>@proxy.example.invalid:3128/a@b"
        );
        assert_eq!(
            mask_url("https://api.example.invalid/a@b"),
            "https://api.example.invalid/a@b"
        );
    }
}
