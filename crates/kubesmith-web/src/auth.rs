//! HTTP Basic authentication for listeners that expose the workspace.

use std::fmt;
use std::sync::Arc;

use axum::body::Body;
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;

/// The fixed user name accepted by the password gate.
pub const USERNAME: &str = "kubesmith";
const REALM: &str = "kubesmith";

/// An owned password that never exposes its value in debug output.
#[derive(Clone)]
pub struct AuthPassword(Arc<str>);

impl AuthPassword {
    /// Create a password. Empty values are treated as absent.
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        (!value.is_empty()).then(|| Self(Arc::from(value)))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AuthPassword {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AuthPassword([redacted])")
    }
}

/// Check a request and run the next handler when credentials are valid.
pub async fn middleware(password: AuthPassword, request: Request<Body>, next: Next) -> Response {
    if authorized(request.headers().get(AUTHORIZATION), &password) {
        next.run(request).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            [(WWW_AUTHENTICATE, format!("Basic realm=\"{REALM}\""))],
            "authentication required",
        )
            .into_response()
    }
}

fn authorized(value: Option<&axum::http::HeaderValue>, password: &AuthPassword) -> bool {
    let Some(value) = value.and_then(|value| value.to_str().ok()) else {
        return false;
    };
    let Some((scheme, encoded)) = value.split_once(' ') else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return false;
    }
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(encoded) else {
        return false;
    };
    let Ok(credentials) = String::from_utf8(decoded) else {
        return false;
    };
    let Some((username, supplied)) = credentials.split_once(':') else {
        return false;
    };
    username == USERNAME && supplied == password.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::http::{HeaderValue, Request};
    use axum::middleware::from_fn;
    use axum::routing::get;
    use tower::ServiceExt;

    fn header(user: &str, password: &str) -> HeaderValue {
        let value = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
        HeaderValue::from_str(&format!("Basic {value}")).unwrap()
    }

    #[test]
    fn accepts_basic_scheme_without_case_sensitivity() {
        let password = AuthPassword::new("fictional-password").unwrap();
        let mut value = header(USERNAME, password.as_str());
        value.set_sensitive(true);
        let text = value.to_str().unwrap().replacen("Basic", "bAsIc", 1);
        assert!(authorized(
            Some(&HeaderValue::from_str(&text).unwrap()),
            &password
        ));
    }

    #[test]
    fn rejects_missing_malformed_and_wrong_credentials() {
        let password = AuthPassword::new("fictional-password").unwrap();
        assert!(!format!("{password:?}").contains("fictional-password"));
        assert!(!authorized(None, &password));
        assert!(!authorized(
            Some(&HeaderValue::from_static("Bearer fictional-token")),
            &password
        ));
        assert!(!authorized(
            Some(&header(USERNAME, "wrong-password")),
            &password
        ));
        assert!(!authorized(
            Some(&header("other-user", password.as_str())),
            &password
        ));
    }

    #[tokio::test]
    async fn middleware_returns_a_challenge_and_keeps_handlers_unreached() {
        let password = AuthPassword::new("fictional-password").unwrap();
        let app = Router::new()
            .route("/", get(|| async { "reached" }))
            .layer(from_fn(move |request, next| {
                middleware(password.clone(), request, next)
            }));
        let response = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            response.headers()[WWW_AUTHENTICATE],
            "Basic realm=\"kubesmith\""
        );
    }

    #[tokio::test]
    async fn middleware_reaches_handler_with_correct_credentials() {
        let password = AuthPassword::new("fictional-password").unwrap();
        let header = header(USERNAME, password.as_str());
        let app = Router::new()
            .route("/", get(|| async { "reached" }))
            .layer(from_fn(move |request, next| {
                middleware(password.clone(), request, next)
            }));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/")
                    .header(AUTHORIZATION, header)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
}
