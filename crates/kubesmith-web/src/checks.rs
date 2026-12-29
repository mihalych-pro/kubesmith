//! The checks of the `Host` and `Origin` headers in front of all routes.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::HOST;
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use kubesmith_core::host::is_host_name;
use tower_http::csrf::CsrfLayer;

/// The host names that the server accepts in addition to the loopback names and IP literals.
/// The names are lowercase.
#[derive(Debug, Clone, Default)]
pub(crate) struct AllowedHosts(Arc<[String]>);

impl AllowedHosts {
    /// Make the set from the names of `--allowed-host`. The comparison ignores the case.
    pub(crate) fn new(names: &[String]) -> Self {
        Self(names.iter().map(|name| name.to_ascii_lowercase()).collect())
    }

    fn contains(&self, name: &str) -> bool {
        self.0.iter().any(|allowed| allowed == name)
    }
}

/// Wrap `routes` in the two checks. The Host check is the outer layer, so a request
/// with a wrong `Host` never reaches the cross-origin check.
pub(crate) fn with_checks(routes: Router, allowed: AllowedHosts) -> Router {
    routes
        .layer(CsrfLayer::new())
        .layer(from_fn_with_state(allowed, check_host))
}

/// Pass a request with an accepted `Host` or without `Host`. Answer any other request with
/// `403` and the text of [`rejection_text`], and write the same text to stderr.
async fn check_host(State(allowed): State<AllowedHosts>, request: Request, next: Next) -> Response {
    let Some(value) = request.headers().get(HOST) else {
        return next.run(request).await;
    };
    let value = String::from_utf8_lossy(value.as_bytes()).to_ascii_lowercase();
    match host_name(&value) {
        Some(name) if name_is_allowed(name, &allowed) => next.run(request).await,
        name => {
            let text = rejection_text(name.unwrap_or(&value));
            eprintln!("{text}");
            (StatusCode::FORBIDDEN, text).into_response()
        }
    }
}

/// Return the text of the answer to a request with the host name `name`.
/// The text gives the `--allowed-host` advice only when the flag accepts `name`.
fn rejection_text(name: &str) -> String {
    if name.is_empty() {
        "the Host header has no host name".to_owned()
    } else if is_host_name(name) {
        format!("host {name} is not allowed; start kubesmith with --allowed-host {name}")
    } else {
        format!("host {name} is not allowed")
    }
}

/// Return the name part of the `Host` value `value`: the value without `:PORT`.
/// The name of an IPv6 address keeps its brackets, for example `[::1]`.
/// Return `None` when the text after the name is not empty and not `:` with digits.
fn host_name(value: &str) -> Option<&str> {
    let end = if value.starts_with('[') {
        value.find(']').map_or(value.len(), |index| index + 1)
    } else {
        value.find(':').unwrap_or(value.len())
    };
    let (name, rest) = value.split_at(end);
    let port_is_valid = rest.is_empty()
        || rest
            .strip_prefix(':')
            .is_some_and(|port| port.bytes().all(|byte| byte.is_ascii_digit()));
    port_is_valid.then_some(name)
}

/// Return true when the server accepts the lowercase host name `name`: `localhost`,
/// a name under `.localhost`, an IPv4 address, an IPv6 address in brackets or an allowed name.
fn name_is_allowed(name: &str, allowed: &AllowedHosts) -> bool {
    if let Some(address) = name
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return address.parse::<Ipv6Addr>().is_ok();
    }
    name == "localhost"
        || name.ends_with(".localhost")
        || name.parse::<Ipv4Addr>().is_ok()
        || allowed.contains(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(names: &[&str]) -> AllowedHosts {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        AllowedHosts::new(&names)
    }

    fn accepts(value: &str, allowed: &AllowedHosts) -> bool {
        host_name(value).is_some_and(|name| name_is_allowed(name, allowed))
    }

    #[test]
    fn host_name_drops_the_port() {
        assert_eq!(host_name("localhost:8820"), Some("localhost"));
        assert_eq!(host_name("127.0.0.1:8820"), Some("127.0.0.1"));
        assert_eq!(host_name("[::1]:8820"), Some("[::1]"));
        assert_eq!(host_name("kube.lan"), Some("kube.lan"));
        assert_eq!(host_name("[::1]"), Some("[::1]"));
        assert_eq!(host_name("localhost:"), Some("localhost"));
    }

    #[test]
    fn host_name_rejects_text_after_the_name_that_is_not_a_port() {
        for value in ["localhost:abc", "[::1]x", "[::1]:80:80", "localhost:80:80"] {
            assert_eq!(host_name(value), None, "value {value}");
        }
    }

    #[test]
    fn loopback_names_and_ip_literals_are_accepted() {
        let none = AllowedHosts::default();
        for value in [
            "localhost",
            "localhost:8820",
            "app.localhost",
            "app.localhost:8820",
            "127.0.0.1",
            "127.0.0.1:8820",
            "192.168.1.5:8820",
            "[::1]",
            "[::1]:8820",
            "[fe80::1]:8820",
        ] {
            assert!(accepts(value, &none), "value {value}");
        }
    }

    #[test]
    fn other_names_are_rejected() {
        let none = AllowedHosts::default();
        for value in [
            "evil.example",
            "evil.example:8820",
            "evillocalhost",
            "localhost.evil.example",
            "[localhost]",
            "[127.0.0.1]",
            "::1",
            "",
        ] {
            assert!(!accepts(value, &none), "value {value}");
        }
    }

    #[test]
    fn allowed_names_are_accepted_exactly_and_without_case() {
        let kube = allowed(&["Kube.LAN"]);
        assert!(accepts("kube.lan:8820", &kube));
        assert!(accepts("kube.lan", &kube));
        assert!(!accepts("api.kube.lan", &kube));
        assert!(!accepts("kube.lan.evil.example", &kube));
    }

    #[test]
    fn rejection_text_gives_no_advice_for_a_name_that_the_flag_rejects() {
        for name in ["localhost.", "kube_lan", "[localhost]", "-evil.example"] {
            assert_eq!(
                rejection_text(name),
                format!("host {name} is not allowed"),
                "name {name}"
            );
        }
    }
}
