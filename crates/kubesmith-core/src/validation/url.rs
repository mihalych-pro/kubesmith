//! The URL rules of `server` and `proxy-url`, with the accept and refuse decisions of Go
//! `net/url.Parse` (Go 1.27.5 `src/net/url/url.go`).
//!
//! Only the checks that decide whether Go refuses a text are ported. The parse result keeps
//! the scheme, the host and the path, because the client-go rules read them.

use std::net::Ipv6Addr;

/// The parts of a parsed URL that the rules read.
#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedUrl {
    /// The scheme in lowercase. Empty when the text has none.
    scheme: String,
    /// The host with its port, as written. Empty when the text has no authority.
    host: String,
    /// The path after percent decoding.
    path: Vec<u8>,
}

/// The problem of a `server` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ServerProblem {
    /// client-go cannot use the value as a URL or a host and port pair.
    Invalid,
    /// The URL has a scheme that the Go HTTP transport does not support.
    SchemeUnsupported(String),
}

/// The highest TCP port. Go `net.Dial` refuses a larger port.
const MAX_PORT: u32 = 65_535;

/// Return the problem of the `server` value, or `None` when kubectl can connect with it.
///
/// The rules are those of client-go `rest/url_utils.go` lines 30-48: a value that does not
/// parse as a URL with a scheme and a host is parsed again with `https://` in front, and then
/// a path other than empty or `/` is refused. The Go HTTP transport supports only `http` and
/// `https` and refuses a URL without a host (`http: no Host in request URL`), and Go `net.Dial`
/// refuses a port above 65535.
pub(super) fn server_problem(server: &str) -> Option<ServerProblem> {
    let url = match parse(server) {
        Ok(url) if !url.scheme.is_empty() && !url.host.is_empty() => url,
        _ => {
            let Ok(url) = parse(&format!("https://{server}")) else {
                return Some(ServerProblem::Invalid);
            };
            if url.host.is_empty() || (!url.path.is_empty() && url.path != b"/") {
                return Some(ServerProblem::Invalid);
            }
            url
        }
    };
    if url.scheme != "http" && url.scheme != "https" {
        return Some(ServerProblem::SchemeUnsupported(url.scheme));
    }
    port_too_large(&url.host).then_some(ServerProblem::Invalid)
}

/// Return true when `proxy` is a valid `proxy-url`: a Go URL with the scheme `http`, `https` or
/// `socks5` (client-go `tools/clientcmd/helpers.go` lines 38-50).
pub(super) fn is_valid_proxy(proxy: &str) -> bool {
    parse(proxy).is_ok_and(|url| matches!(url.scheme.as_str(), "http" | "https" | "socks5"))
}

/// Check the explicit address of a new connection. Do not infer a scheme.
pub(crate) fn editor_url(text: &str, proxy: bool) -> bool {
    if text.contains(char::is_whitespace) || text.contains(char::is_control) || text.contains('\\')
    {
        return false;
    }
    let Ok(url) = parse(text) else {
        return false;
    };
    if !matches!(url.scheme.as_str(), "http" | "https") && !(proxy && url.scheme == "socks5") {
        return false;
    }
    editor_host(&url.host)
}

/// Apply the HTTP Host and SplitHostPort checks after URL parsing.
fn editor_host(host: &str) -> bool {
    if host.is_empty() || host.starts_with(':') || host.contains(['<', '>', '"']) {
        return false;
    }
    let port = if let Some(literal) = host.strip_prefix('[') {
        let Some((address, suffix)) = literal.split_once(']') else {
            return false;
        };
        // Go decodes the zone before it checks the host header and the brackets.
        if let Some((_, zone)) = address.split_once("%25")
            && !unescape(zone.as_bytes(), Mode::Zone)
                .is_ok_and(|bytes| !bytes.iter().any(|byte| b"<>\" []".contains(byte)))
        {
            return false;
        }
        suffix
    } else {
        if host.contains(']') {
            return false;
        }
        &host[host.find(':').unwrap_or(host.len())..]
    };
    port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|digits| digits.parse::<u16>().is_ok_and(|number| number > 0))
}

/// Return true when the port of `host` has digits and is above `MAX_PORT`.
fn port_too_large(host: &str) -> bool {
    let after_brackets = host.rfind(']').map_or(host, |close| &host[close + 1..]);
    let Some((_, port)) = after_brackets.rsplit_once(':') else {
        return false;
    };
    !port.is_empty() && !port.parse::<u32>().is_ok_and(|number| number <= MAX_PORT)
}

/// The refusal of Go `url.Parse`. The reason is not needed.
#[derive(Debug, PartialEq, Eq)]
struct Refused;

/// Parse `raw` as Go `url.Parse` does (`url.go` `Parse`).
fn parse(raw: &str) -> Result<ParsedUrl, Refused> {
    let (before, fragment) = raw.split_once('#').unwrap_or((raw, ""));
    let url = parse_without_fragment(before)?;
    if !fragment.is_empty() {
        unescape(fragment.as_bytes(), Mode::Other)?;
    }
    Ok(url)
}

/// Parse a URL without its fragment (`url.go` `parse` with `viaRequest` false).
fn parse_without_fragment(raw: &str) -> Result<ParsedUrl, Refused> {
    if raw.bytes().any(|byte| byte < b' ' || byte == 0x7f) {
        return Err(Refused);
    }
    if raw == "*" {
        return Ok(ParsedUrl {
            path: b"*".to_vec(),
            ..ParsedUrl::default()
        });
    }
    let (scheme, rest) = scheme(raw)?;
    let mut url = ParsedUrl {
        scheme: scheme.to_ascii_lowercase(),
        ..ParsedUrl::default()
    };
    let rest = match rest.strip_suffix('?') {
        Some(stripped) if rest.matches('?').count() == 1 => stripped,
        _ => rest.split_once('?').map_or(rest, |(before, _)| before),
    };
    if !rest.starts_with('/') {
        if !url.scheme.is_empty() {
            // A rootless path after a scheme is opaque.
            return Ok(url);
        }
        let segment = rest.split_once('/').map_or(rest, |(first, _)| first);
        if segment.contains(':') {
            return Err(Refused);
        }
    }
    let mut path = rest;
    if (!url.scheme.is_empty() || !rest.starts_with("///")) && rest.starts_with("//") {
        let authority_and_path = &rest[2..];
        let (authority, after) = match authority_and_path.find('/') {
            Some(slash) => authority_and_path.split_at(slash),
            None => (authority_and_path, ""),
        };
        url.host = authority_host(&url.scheme, authority)?.to_owned();
        path = after;
    }
    url.path = unescape(path.as_bytes(), Mode::Other)?;
    Ok(url)
}

/// Split a leading `scheme:` off `raw` (`url.go` `getScheme`). A text without a valid scheme
/// gives an empty scheme and the whole text.
fn scheme(raw: &str) -> Result<(&str, &str), Refused> {
    for (index, byte) in raw.bytes().enumerate() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' => {}
            b'0'..=b'9' | b'+' | b'-' | b'.' if index > 0 => {}
            b':' if index == 0 => return Err(Refused),
            b':' => return Ok((&raw[..index], &raw[index + 1..])),
            _ => return Ok(("", raw)),
        }
    }
    Ok(("", raw))
}

/// Check the authority and return its host with the port (`url.go` `parseAuthority`).
fn authority_host<'a>(scheme: &str, authority: &'a str) -> Result<&'a str, Refused> {
    let (user_info, host) = match authority.rfind('@') {
        Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
        None => (None, authority),
    };
    check_host(scheme, host)?;
    if let Some(user_info) = user_info {
        if !user_info.chars().all(is_user_info_char) {
            return Err(Refused);
        }
        unescape(user_info.as_bytes(), Mode::Other)?;
    }
    Ok(host)
}

/// Return true for a character that Go accepts in user information (`url.go`
/// `validUserinfo`).
fn is_user_info_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || "-._:~!$&'()*+,;=%@".contains(character)
}

/// Check a host with an optional port (`url.go` `parseHost`).
fn check_host(scheme: &str, host: &str) -> Result<(), Refused> {
    match host.rfind('[') {
        Some(0) => return check_ip_literal(host),
        Some(_) => return Err(Refused),
        None => {}
    }
    if let Some(first) = host.find(':') {
        let last = host.rfind(':').unwrap_or(first);
        // Go 1.27 keeps the first colon for http and https (`urlstrictcolons`), so a second
        // colon makes the port invalid. Other schemes take the last colon.
        let colon = if scheme == "http" || scheme == "https" {
            first
        } else {
            last
        };
        if !is_valid_optional_port(&host[colon..]) {
            return Err(Refused);
        }
    }
    unescape(host.as_bytes(), Mode::Host).map(|_| ())
}

/// Check a host of the form `[address]` or `[address]:port`.
fn check_ip_literal(host: &str) -> Result<(), Refused> {
    let close = host.rfind(']').ok_or(Refused)?;
    let port = &host[close + 1..];
    if !is_valid_optional_port(port) {
        return Err(Refused);
    }
    unescape(port.as_bytes(), Mode::Host)?;
    let inside = &host[1..close];
    let mut address = match inside.find("%25") {
        Some(zone) => {
            let mut address = unescape(&inside.as_bytes()[..zone], Mode::Host)?;
            address.extend(unescape(&inside.as_bytes()[zone..], Mode::Zone)?);
            address
        }
        None => unescape(inside.as_bytes(), Mode::Host)?,
    };
    // Go `netip.ParseAddr` reads a zone after `%`. The zone must not be empty.
    if let Some(percent) = address.iter().position(|&byte| byte == b'%') {
        if percent + 1 == address.len() {
            return Err(Refused);
        }
        address.truncate(percent);
    }
    let text = std::str::from_utf8(&address).map_err(|_| Refused)?;
    text.parse::<Ipv6Addr>().map(|_| ()).map_err(|_| Refused)
}

/// Return true when `port` is empty or `:` followed by digits (`url.go` `validOptionalPort`).
fn is_valid_optional_port(port: &str) -> bool {
    port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The part of a URL that `unescape` checks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// A host: only some ASCII characters, and a percent escape only for a non-ASCII byte.
    Host,
    /// The zone of an IPv6 literal.
    Zone,
    /// The path, the fragment or the user information: only the escapes are checked.
    Other,
}

/// Decode the percent escapes of `text` as Go `unescape` does, and refuse what it refuses.
fn unescape(text: &[u8], mode: Mode) -> Result<Vec<u8>, Refused> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let byte = text[index];
        if byte == b'%' {
            let (Some(&high), Some(&low)) = (text.get(index + 1), text.get(index + 2)) else {
                return Err(Refused);
            };
            let (Some(high_value), Some(low_value)) = (hex(high), hex(low)) else {
                return Err(Refused);
            };
            let is_percent = high == b'2' && low == b'5';
            if mode == Mode::Host && high_value < 8 && !is_percent {
                return Err(Refused);
            }
            let value = high_value << 4 | low_value;
            if mode == Mode::Zone && !is_percent && value != b' ' && host_needs_escape(value) {
                return Err(Refused);
            }
            decoded.push(value);
            index += 3;
            continue;
        }
        if mode != Mode::Other && byte < 0x80 && host_needs_escape(byte) {
            return Err(Refused);
        }
        decoded.push(byte);
        index += 1;
    }
    Ok(decoded)
}

/// Return the value of a hexadecimal digit.
fn hex(byte: u8) -> Option<u8> {
    (byte as char)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

/// Return true for an ASCII byte that Go does not accept as it is in a host (`shouldEscape`
/// with `encodeHost`).
fn host_needs_escape(byte: u8) -> bool {
    !(byte.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=:[]<>\"".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values and the result of kubectl v1.36.1 `get --raw /` on 2026-12-09, with `server` set to
    /// the value. `None` means kubectl tried to connect.
    const SERVER_PROBES: [(&str, Option<ServerProblem>); 34] = [
        ("https://127.0.0.1:1", None),
        ("127.0.0.1:1", None),
        ("127.0.0.1:1/", None),
        ("127.0.0.1:1/prefix", Some(ServerProblem::Invalid)),
        ("https://127.0.0.1:1/prefix", None),
        ("https://127.0.0.1:abc", Some(ServerProblem::Invalid)),
        ("https://127.0.0.1 x:1", Some(ServerProblem::Invalid)),
        ("https://127.0.0.1:1:2", Some(ServerProblem::Invalid)),
        ("https://[::1]:1", None),
        ("https://[127.0.0.1]:1", Some(ServerProblem::Invalid)),
        ("https://127.0.0.1:1#frag", None),
        ("https://user:pw@127.0.0.1:1", None),
        ("https://127.0.0.1:1/%zz", Some(ServerProblem::Invalid)),
        ("https://127.0.0.1%41:1", Some(ServerProblem::Invalid)),
        ("HTTPS://127.0.0.1:1", None),
        (":1", None),
        ("//127.0.0.1:1", Some(ServerProblem::Invalid)),
        ("http://", Some(ServerProblem::Invalid)),
        ("https://127.0.0.1:99999", Some(ServerProblem::Invalid)),
        ("localhost:1", None),
        ("https://x[y]:1", Some(ServerProblem::Invalid)),
        ("https://127.0.0.1:1?%zz", None),
        ("https://127.0.0.1:1#%zz", Some(ServerProblem::Invalid)),
        ("unix:///tmp/x", Some(ServerProblem::Invalid)),
        ("https://us er@127.0.0.1:1", Some(ServerProblem::Invalid)),
        ("https://[fe80::1%25en0]:1", None),
        ("https://[::1", Some(ServerProblem::Invalid)),
        ("dev.example.invalid:6443", None),
        (
            "dev.example.invalid:6443/prefix",
            Some(ServerProblem::Invalid),
        ),
        ("/", Some(ServerProblem::Invalid)),
        ("#x", Some(ServerProblem::Invalid)),
        ("?x", Some(ServerProblem::Invalid)),
        ("@", Some(ServerProblem::Invalid)),
        ("https:///", Some(ServerProblem::Invalid)),
    ];

    #[test]
    fn server_values_match_the_kubectl_probes() {
        for (value, expected) in SERVER_PROBES {
            assert_eq!(server_problem(value), expected, "{value}");
        }
    }

    #[test]
    fn a_server_scheme_other_than_http_is_unsupported() {
        assert_eq!(
            server_problem("ftp://127.0.0.1:1"),
            Some(ServerProblem::SchemeUnsupported("ftp".to_owned()))
        );
        assert_eq!(
            server_problem("FTP://dev.example.invalid"),
            Some(ServerProblem::SchemeUnsupported("ftp".to_owned()))
        );
        assert_eq!(server_problem("http://127.0.0.1:1"), None);
    }

    /// Values and the result of kubectl v1.36.1 with `proxy-url` set to the value on 2026-12-09.
    const PROXY_PROBES: [(&str, bool); 13] = [
        ("http://127.0.0.1:3128", true),
        ("socks5://127.0.0.1:1080", true),
        ("proxy.example.invalid:3128", false),
        ("127.0.0.1:3128", false),
        ("ftp://127.0.0.1:21", false),
        ("HTTP://127.0.0.1:3128", true),
        ("http://a b:1", false),
        ("socks4://127.0.0.1:1", false),
        ("http://127.0.0.1:abc", false),
        ("https://", true),
        ("http:x", true),
        ("http://127.0.0.1:1/%zz", false),
        ("ftp://user:MARKER@proxy.example.invalid", false),
    ];

    #[test]
    fn proxy_values_match_the_kubectl_probes() {
        for (value, valid) in PROXY_PROBES {
            assert_eq!(is_valid_proxy(value), valid, "{value}");
        }
    }

    #[test]
    fn control_characters_and_a_leading_colon_are_refused() {
        assert_eq!(parse("http://a\tb"), Err(Refused));
        assert_eq!(parse("http://a\u{7f}"), Err(Refused));
        assert_eq!(parse(":x"), Err(Refused));
    }

    #[test]
    fn parse_keeps_scheme_host_and_decoded_path() {
        let url = parse("HTTPS://user@dev.example.invalid:6443/a%2Fb?x#y").unwrap();
        assert_eq!(url.scheme, "https");
        assert_eq!(url.host, "dev.example.invalid:6443");
        assert_eq!(url.path, b"/a/b");
    }

    #[test]
    fn hosts_accept_go_sub_delimiters_and_non_ascii_bytes() {
        assert!(parse("http://a!$&'()*+,;=b.example.invalid").is_ok());
        assert!(parse("http://bücher.example.invalid").is_ok());
        assert!(parse("http://a%C3%BC.example.invalid").is_ok());
        assert_eq!(parse("http://a%41.example.invalid"), Err(Refused));
        assert_eq!(parse("http://a\\b"), Err(Refused));
    }

    #[test]
    fn other_schemes_take_the_last_colon_of_the_host() {
        assert!(parse("mongodb://a:1,b:2").is_ok());
        assert!(parse("mongodb://a:b:2").is_ok());
        assert!(parse("http://a:1,b:2").is_err());
        assert!(parse("http://a:b:2").is_err());
    }

    #[test]
    fn ip_literals_need_an_ipv6_address_and_a_zone_with_text() {
        assert!(parse("http://[::ffff:127.0.0.1]:1").is_ok());
        assert!(parse("http://[fe80::1%25]:1").is_err());
        assert!(parse("http://[::1]x").is_err());
        assert!(parse("http://a[::1]").is_err());
    }

    #[test]
    fn user_information_with_other_characters_is_refused() {
        assert!(parse("http://a@b@dev.example.invalid").is_ok());
        assert!(parse("http://ü@dev.example.invalid").is_err());
        assert!(parse("http://a%zz@dev.example.invalid").is_err());
    }
}
