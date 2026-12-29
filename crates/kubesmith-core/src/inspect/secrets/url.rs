//! The user info of a URL, as Go `net/url` reads it.

use std::ops::Range;

/// Return the byte range of the user info of `url`, or `None` when the URL
/// has no user info or an empty one.
///
/// The authority starts after `scheme://`, or after `//` at the start of a
/// URL without a scheme. It ends at the first `/`, `?` or `#`. The user info
/// is the text of the authority before its last `@`.
pub fn url_user_info(url: &str) -> Option<Range<usize>> {
    let start = authority_start(url)?;
    let rest = &url[start..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let at = rest[..end].rfind('@')?;
    (at > 0).then_some(start..start + at)
}

/// The scheme that client-go puts in front of a `server` value without a
/// scheme or a host.
const SERVER_SCHEME: &str = "https://";

/// Return the byte range of the user info of the cluster `server` URL, or
/// `None` when it has no user info or an empty one.
///
/// The function scans `server` as [`url_user_info`] does. When that scan
/// finds no user info, it scans `https://` and `server` again, as client-go
/// does for a value without a scheme, and returns the range in `server`.
pub fn server_user_info(server: &str) -> Option<Range<usize>> {
    url_user_info(server).or_else(|| {
        let range = url_user_info(&format!("{SERVER_SCHEME}{server}"))?;
        Some(range.start - SERVER_SCHEME.len()..range.end - SERVER_SCHEME.len())
    })
}

/// Return the byte position where the authority of `url` starts, or `None`
/// when `url` has no authority.
fn authority_start(url: &str) -> Option<usize> {
    if url.starts_with("//") {
        return (!url.starts_with("///")).then_some(2);
    }
    let (scheme, rest) = url.split_once(':')?;
    (is_scheme(scheme) && rest.starts_with("//")).then_some(scheme.len() + 3)
}

/// Return true when `text` is a URL scheme: a letter, then letters, digits,
/// `+`, `-` or `.`.
fn is_scheme(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|char| char.is_ascii_alphanumeric() || matches!(char, '+' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Return the user info text of `url`.
    fn user_info(url: &str) -> Option<&str> {
        url_user_info(url).map(|range| &url[range])
    }

    #[test]
    fn finds_user_and_password() {
        let url = "http://bob:pw@proxy.example.invalid:3128";
        assert_eq!(url_user_info(url), Some(7..13));
        assert_eq!(user_info(url), Some("bob:pw"));
    }

    #[test]
    fn finds_user_without_password_and_any_scheme() {
        assert_eq!(user_info("socks5://bob@proxy.example.invalid"), Some("bob"));
        assert_eq!(
            user_info("HTTPS://bob@api.example.invalid/path"),
            Some("bob")
        );
        assert_eq!(user_info("git+ssh://bob@host.invalid"), Some("bob"));
    }

    #[test]
    fn user_info_ends_at_the_last_at_sign_of_the_authority() {
        assert_eq!(
            user_info("http://bob:p@ss@proxy.example.invalid/a@b"),
            Some("bob:p@ss")
        );
    }

    #[test]
    fn at_sign_after_the_authority_is_no_user_info() {
        assert_eq!(user_info("https://api.example.invalid/a@b"), None);
        assert_eq!(user_info("https://api.example.invalid?user=a@b"), None);
        assert_eq!(user_info("https://api.example.invalid#a@b"), None);
    }

    #[test]
    fn url_without_scheme_has_no_user_info() {
        assert_eq!(user_info("bob:pw@proxy.example.invalid:3128"), None);
        assert_eq!(user_info("bob@proxy.example.invalid:3128"), None);
        assert_eq!(user_info("proxy.example.invalid:3128"), None);
        assert_eq!(user_info("1http://bob@host.invalid"), None);
        assert_eq!(user_info("://bob@host.invalid"), None);
        assert_eq!(user_info(""), None);
    }

    #[test]
    fn authority_without_scheme_has_user_info() {
        assert_eq!(user_info("//bob:pw@host.invalid"), Some("bob:pw"));
        assert_eq!(user_info("///bob:pw@host.invalid"), None);
    }

    #[test]
    fn ipv6_host_keeps_the_user_info() {
        assert_eq!(
            user_info("http://bob:pw@[2001:db8::1]:8080/"),
            Some("bob:pw")
        );
        assert_eq!(user_info("http://[2001:db8::1]:8080/"), None);
    }

    #[test]
    fn scheme_with_a_dot_keeps_the_user_info() {
        assert_eq!(user_info("git+ssh.x://u:p@host.invalid"), Some("u:p"));
    }

    /// Return the user info text of the cluster `server` URL `server`.
    fn server_info(server: &str) -> Option<&str> {
        server_user_info(server).map(|range| &server[range])
    }

    #[test]
    fn server_without_a_scheme_is_read_with_https_in_front() {
        let server = "alice:fictional-pw@127.0.0.1:18089";
        assert_eq!(server_user_info(server), Some(0..18));
        assert_eq!(server_info(server), Some("alice:fictional-pw"));
        assert_eq!(server_info("alice@host.invalid:6443"), Some("alice"));
        assert_eq!(server_info("alice:pw@host.invalid"), Some("alice:pw"));
    }

    #[test]
    fn server_with_a_scheme_and_host_is_read_once() {
        assert_eq!(
            server_info("https://alice:pw@api.example.invalid"),
            Some("alice:pw")
        );
        assert_eq!(server_info("https://api.example.invalid/a@b"), None);
        assert_eq!(server_info("api.example.invalid:6443"), None);
        assert_eq!(server_info("api.example.invalid:6443/a@b"), None);
        assert_eq!(server_info(""), None);
    }

    #[test]
    fn server_with_an_empty_host_keeps_the_user_info_of_the_first_scan() {
        // client-go refuses this value, but the file still holds the password.
        assert_eq!(server_info("https://alice:pw@"), Some("alice:pw"));
        assert_eq!(server_info("https://"), None);
    }

    #[test]
    fn server_with_an_invalid_scheme_is_read_with_https_in_front() {
        assert_eq!(server_info("a@b://c.invalid"), Some("a"));
    }

    #[test]
    fn empty_user_info_is_none() {
        assert_eq!(user_info("http://@host.invalid"), None);
    }

    #[test]
    fn range_is_in_bytes_for_non_ascii_text() {
        let url = "http://jürgen:päss@host.invalid";
        assert_eq!(user_info(url), Some("jürgen:päss"));
    }
}
