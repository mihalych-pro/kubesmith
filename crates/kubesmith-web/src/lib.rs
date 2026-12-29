//! The HTTP server of the kubesmith web mode: the API and the embedded frontend on one origin.

mod auth;
mod checks;
mod frontend;
mod server;
mod settings;
mod transfer;
mod workspace;

use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use kubesmith_app::commands::{
    self, AppInfo, BrowserTransferContext, SettingsContext, WorkspaceReadContext,
    WorkspaceReadScope,
};
use kubesmith_app::workspace::WorkspaceSubmission;
use kubesmith_app::{AppError, AppErrorKind};

use checks::{AllowedHosts, with_checks};
use frontend::{AssetLookup, Frontend, embedded_asset, serve_asset};

pub use auth::AuthPassword;
pub use server::{
    DEFAULT_ADDRESS, Listen, ServeError, serve, serve_router, serve_router_at,
    serve_router_at_with_notice, serve_router_at_with_notice_and_password, serve_with_password,
};

/// The read and transfer contexts for one browser owner.
#[derive(Clone)]
pub struct BrowserWorkspace {
    read: WorkspaceReadContext,
    settings: SettingsContext,
    transfer: BrowserTransferContext,
}

impl BrowserWorkspace {
    pub fn new(submission: WorkspaceSubmission) -> Result<Self, AppError> {
        Ok(Self {
            read: WorkspaceReadContext::new(submission.cache(), WorkspaceReadScope::Browser),
            settings: SettingsContext::new(submission.clone()),
            transfer: BrowserTransferContext::new(submission)?,
        })
    }
}

/// Build the router: `/healthz`, `/version`, the API under `/api` and the embedded frontend
/// for all other paths. The `Host` check and the cross-origin check run before each route.
/// `allowed_hosts` holds the names of `--allowed-host`. The host supplies the browser workspace.
pub fn router(allowed_hosts: &[String], workspace: BrowserWorkspace) -> Router {
    router_with_password(allowed_hosts, workspace, None)
}

/// Build the browser router with an optional Basic authentication gate.
pub fn router_with_password(
    allowed_hosts: &[String],
    workspace: BrowserWorkspace,
    password: Option<AuthPassword>,
) -> Router {
    let routes = with_checks(
        routes(embedded_asset::<Frontend>, workspace),
        AllowedHosts::new(allowed_hosts),
    );
    password.map_or(routes.clone(), |password| {
        routes.layer(axum::middleware::from_fn(move |request, next| {
            auth::middleware(password.clone(), request, next)
        }))
    })
}

/// Apply the same Host and Origin checks to a non-web route set.
pub fn with_host_checks(allowed_hosts: &[String], routes: Router) -> Router {
    with_host_checks_and_password(allowed_hosts, routes, None)
}

/// Apply Host, Origin and optional Basic authentication checks to a route set.
pub fn with_host_checks_and_password(
    allowed_hosts: &[String],
    routes: Router,
    password: Option<AuthPassword>,
) -> Router {
    let routes = with_checks(routes, AllowedHosts::new(allowed_hosts));
    password.map_or(routes.clone(), |password| {
        routes.layer(axum::middleware::from_fn(move |request, next| {
            auth::middleware(password.clone(), request, next)
        }))
    })
}

/// Build the routes without the checks, with `lookup` as the source of the frontend files.
fn routes(lookup: AssetLookup, workspace: BrowserWorkspace) -> Router {
    let frontend =
        move |uri: Uri, headers: HeaderMap| async move { serve_asset(lookup, &uri, &headers) };
    Router::new()
        .nest("/api", api_router(workspace).fallback(api_not_found))
        // The nested router does not match `/api/`. This route keeps it out of the frontend.
        .route("/api/", any(api_not_found))
        .route("/healthz", get(healthz))
        .route("/version", get(version))
        .fallback(get(frontend))
}

/// Build the router of the API. The paths are relative to `/api`.
fn api_router(workspace: BrowserWorkspace) -> Router {
    workspace::routes(workspace.read)
        .merge(settings::routes(workspace.settings))
        .merge(transfer::routes(workspace.transfer))
        .route("/app-info", get(app_info))
}

/// Answer an unknown API path with `404` and the error JSON.
async fn api_not_found() -> HttpError {
    HttpError::from(AppError::new(
        AppErrorKind::NotFound,
        "no API route matches the request",
    ))
}

/// Answer the health check with the text `ok`.
async fn healthz() -> &'static str {
    "ok"
}

/// Answer with the version line of this build.
async fn version() -> String {
    kubesmith_app::version_line()
}

/// Answer with the result of the command `app_info` as JSON.
async fn app_info() -> Json<AppInfo> {
    Json(commands::app_info())
}

/// A command error as an HTTP response. Handlers of fallible commands return
/// `Result<Json<T>, HttpError>`.
#[derive(Debug)]
pub struct HttpError(AppError);

impl From<AppError> for HttpError {
    fn from(error: AppError) -> Self {
        Self(error)
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        error_response(self.0)
    }
}

/// Map a command error to the status of its kind and the error JSON as the body.
fn error_response(error: AppError) -> Response {
    let status = match error.kind() {
        AppErrorKind::NotFound => StatusCode::NOT_FOUND,
        AppErrorKind::InvalidInput => StatusCode::BAD_REQUEST,
        AppErrorKind::Io | AppErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(error)).into_response()
}

#[cfg(test)]
fn test_settings() -> kubesmith_core::settings::Loaded {
    use kubesmith_core::settings::{self, Overrides, Platform, SearchEnv};

    let search = SearchEnv {
        system_folder: None,
        ..SearchEnv::new(Platform::Unix)
    };
    settings::load(&search, Overrides::default()).unwrap()
}

#[cfg(test)]
fn test_context() -> BrowserWorkspace {
    use std::sync::OnceLock;

    use kubesmith_app::workspace::{OwnerStart, WorkspaceOwner};
    use kubesmith_core::inspect::time::UnixTime;

    static CONTEXT: OnceLock<BrowserWorkspace> = OnceLock::new();
    CONTEXT
        .get_or_init(|| {
            let owner = WorkspaceOwner::spawn(
                OwnerStart::Browser {
                    settings: test_settings(),
                },
                1,
                || UnixTime(0),
            )
            .unwrap();
            let context = BrowserWorkspace::new(owner.submission()).unwrap();
            owner.join().unwrap();
            context
        })
        .clone()
}

#[cfg(test)]
mod tests {
    mod browser_transfer;
    mod workspace_routes;

    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::HeaderName;
    use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, HOST, IF_NONE_MATCH, ORIGIN};
    use axum::http::{Method, Request};
    use axum::routing::post;
    use rust_embed::RustEmbed;
    use tower::ServiceExt;

    use crate::frontend::{Asset, MISSING_FRONTEND};

    /// A small built frontend with fictional files.
    #[derive(RustEmbed)]
    #[folder = "tests/fixtures/frontend"]
    struct Fixture;

    const FIXTURE_INDEX: &[u8] = include_bytes!("../tests/fixtures/frontend/index.html");
    const FIXTURE_SCRIPT: &[u8] =
        include_bytes!("../tests/fixtures/frontend/assets/index-fixture.js");

    fn fixture_router() -> Router {
        with_checks(
            routes(embedded_asset::<Fixture>, test_context()),
            AllowedHosts::default(),
        )
    }

    fn empty_router() -> Router {
        fn no_asset(_path: &str) -> Option<Asset> {
            None
        }
        with_checks(routes(no_asset, test_context()), AllowedHosts::default())
    }

    /// The path of the test route that accepts `POST`.
    const WRITE_PATH: &str = "/test-write";

    /// The fixture routes, a `POST` route at [`WRITE_PATH`] and the checks.
    fn write_router() -> Router {
        let routes = routes(embedded_asset::<Fixture>, test_context())
            .route(WRITE_PATH, post(|| async { "written" }));
        with_checks(routes, AllowedHosts::default())
    }

    /// Make a request with the headers `headers`.
    fn request_with(method: Method, uri: &str, headers: &[(HeaderName, &str)]) -> Request<Body> {
        let mut builder = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            builder = builder.header(name, *value);
        }
        builder.body(Body::empty()).expect("valid request")
    }

    /// Send a `POST` to [`WRITE_PATH`] with `Host: localhost:8820` and the headers `headers`.
    async fn write_from(headers: &[(HeaderName, &str)]) -> Reply {
        let mut all = vec![(HOST, "localhost:8820")];
        all.extend_from_slice(headers);
        send_request(write_router(), request_with(Method::POST, WRITE_PATH, &all)).await
    }

    /// Return the names of the `Access-Control-Allow-*` headers of `reply`.
    fn cors_headers(reply: &Reply) -> Vec<String> {
        reply
            .headers
            .keys()
            .map(HeaderName::as_str)
            .filter(|name| name.starts_with("access-control-allow-"))
            .map(str::to_owned)
            .collect()
    }

    /// The parts of a response that the tests check.
    struct Reply {
        status: StatusCode,
        headers: HeaderMap,
        body: Vec<u8>,
    }

    impl Reply {
        fn header(&self, name: HeaderName) -> Option<&str> {
            self.headers
                .get(name)
                .map(|value| value.to_str().expect("ASCII header"))
        }
    }

    async fn read(response: Response) -> Reply {
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body is readable");
        Reply {
            status,
            headers,
            body: body.to_vec(),
        }
    }

    async fn send_request(router: Router, request: Request<Body>) -> Reply {
        let response = router.oneshot(request).await.expect("router is infallible");
        read(response).await
    }

    fn request(method: Method, uri: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .expect("valid request")
    }

    async fn send(method: Method, uri: &str) -> Reply {
        send_request(router(&[], test_context()), request(method, uri)).await
    }

    async fn get_fixture(uri: &str) -> Reply {
        send_request(fixture_router(), request(Method::GET, uri)).await
    }

    #[tokio::test]
    async fn healthz_returns_200_and_ok() {
        let reply = send(Method::GET, "/healthz").await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, b"ok");
    }

    #[tokio::test]
    async fn version_returns_the_app_version_line() {
        let reply = send(Method::GET, "/version").await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, kubesmith_app::version_line().into_bytes());
    }

    #[tokio::test]
    async fn healthz_rejects_post_with_405() {
        let reply = send(Method::POST, "/healthz").await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn app_info_returns_the_command_result_as_json() {
        let reply = send(Method::GET, "/api/app-info").await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.header(CONTENT_TYPE), Some("application/json"));
        let expected = serde_json::to_vec(&commands::app_info()).expect("AppInfo serializes");
        assert_eq!(reply.body, expected);
    }

    #[tokio::test]
    async fn app_info_rejects_post_with_405() {
        let reply = send(Method::POST, "/api/app-info").await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn unknown_api_path_returns_404_with_the_error_json_and_not_the_frontend() {
        let expected = serde_json::to_vec(&AppError::new(
            AppErrorKind::NotFound,
            "no API route matches the request",
        ))
        .expect("AppError serializes");
        for uri in ["/api/missing", "/api", "/api/", "/api/app-info/extra"] {
            let reply = get_fixture(uri).await;
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "status of {uri}");
            assert_eq!(
                reply.header(CONTENT_TYPE),
                Some("application/json"),
                "type of {uri}"
            );
            assert_eq!(reply.body, expected, "body of {uri}");
        }
    }

    #[tokio::test]
    async fn root_returns_index_html_that_revalidates() {
        let reply = get_fixture("/").await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.header(CONTENT_TYPE), Some("text/html"));
        assert_eq!(reply.header(CACHE_CONTROL), Some("no-cache"));
        assert!(reply.header(ETAG).is_some());
        assert_eq!(reply.body, FIXTURE_INDEX);
    }

    #[tokio::test]
    async fn client_route_returns_index_html() {
        let root = get_fixture("/").await;
        for uri in [
            "/servers/prod",
            "/index.html",
            "/assets/missing.js",
            "/apix",
        ] {
            let reply = get_fixture(uri).await;
            assert_eq!(reply.status, StatusCode::OK, "status of {uri}");
            assert_eq!(
                reply.header(CONTENT_TYPE),
                Some("text/html"),
                "type of {uri}"
            );
            assert_eq!(
                reply.header(CACHE_CONTROL),
                Some("no-cache"),
                "cache of {uri}"
            );
            assert_eq!(reply.header(ETAG), root.header(ETAG), "ETag of {uri}");
            assert_eq!(reply.body, FIXTURE_INDEX, "body of {uri}");
        }
    }

    #[tokio::test]
    async fn script_asset_returns_its_mime_type_the_immutable_rule_and_an_etag() {
        let reply = get_fixture("/assets/index-fixture.js").await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.header(CONTENT_TYPE), Some("text/javascript"));
        assert_eq!(
            reply.header(CACHE_CONTROL),
            Some("public, max-age=31536000, immutable")
        );
        let etag = reply.header(ETAG).expect("ETag is set");
        assert!(etag.starts_with('"') && etag.ends_with('"') && etag.len() == 66);
        assert_eq!(reply.body, FIXTURE_SCRIPT);
    }

    #[tokio::test]
    async fn stylesheet_asset_returns_text_css() {
        let reply = get_fixture("/assets/index-fixture.css").await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.header(CONTENT_TYPE), Some("text/css"));
    }

    #[tokio::test]
    async fn different_files_have_different_etags() {
        let script = get_fixture("/assets/index-fixture.js").await;
        let stylesheet = get_fixture("/assets/index-fixture.css").await;
        assert_ne!(script.header(ETAG), stylesheet.header(ETAG));
    }

    #[tokio::test]
    async fn matching_if_none_match_returns_304_without_a_body() {
        let first = get_fixture("/assets/index-fixture.js").await;
        let etag = first.header(ETAG).expect("ETag is set");
        let conditional = Request::builder()
            .uri("/assets/index-fixture.js")
            .header(IF_NONE_MATCH, etag)
            .body(Body::empty())
            .expect("valid request");
        let reply = send_request(fixture_router(), conditional).await;
        assert_eq!(reply.status, StatusCode::NOT_MODIFIED);
        assert_eq!(reply.header(ETAG), Some(etag));
        assert_eq!(
            reply.header(CACHE_CONTROL),
            Some("public, max-age=31536000, immutable")
        );
        assert!(reply.body.is_empty());
    }

    #[tokio::test]
    async fn other_if_none_match_returns_200_with_the_file() {
        let conditional = Request::builder()
            .uri("/assets/index-fixture.js")
            .header(IF_NONE_MATCH, "\"another\"")
            .body(Body::empty())
            .expect("valid request");
        let reply = send_request(fixture_router(), conditional).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, FIXTURE_SCRIPT);
    }

    #[tokio::test]
    async fn frontend_rejects_post_with_405() {
        let reply = send_request(fixture_router(), request(Method::POST, "/")).await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn empty_embed_returns_503_with_the_hint() {
        for uri in ["/", "/servers/prod"] {
            let reply = send_request(empty_router(), request(Method::GET, uri)).await;
            assert_eq!(
                reply.status,
                StatusCode::SERVICE_UNAVAILABLE,
                "status of {uri}"
            );
            assert_eq!(reply.body, MISSING_FRONTEND.as_bytes(), "body of {uri}");
        }
    }

    #[tokio::test]
    async fn empty_embed_keeps_the_api_and_the_health_check() {
        let reply = send_request(empty_router(), request(Method::GET, "/api/app-info")).await;
        assert_eq!(reply.status, StatusCode::OK);
        let reply = send_request(empty_router(), request(Method::GET, "/healthz")).await;
        assert_eq!(reply.status, StatusCode::OK);
    }

    const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

    #[tokio::test]
    async fn loopback_hosts_and_ip_literals_reach_the_routes() {
        for host in [
            "localhost:8820",
            "app.localhost",
            "127.0.0.1:8820",
            "[::1]:8820",
            "LocalHost:8820",
        ] {
            let request = request_with(Method::GET, "/healthz", &[(HOST, host)]);
            let reply = send_request(router(&[], test_context()), request).await;
            assert_eq!(reply.status, StatusCode::OK, "status of {host}");
            assert_eq!(reply.body, b"ok", "body of {host}");
        }
    }

    #[tokio::test]
    async fn other_host_gets_403_with_a_text_that_names_the_flag() {
        for host in ["evil.example", "evil.example:8820", "EVIL.example:8820"] {
            let request = request_with(Method::GET, "/healthz", &[(HOST, host)]);
            let reply = send_request(router(&[], test_context()), request).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "status of {host}");
            assert_eq!(
                reply.header(CONTENT_TYPE),
                Some("text/plain; charset=utf-8"),
                "type of {host}"
            );
            assert_eq!(
                reply.body,
                b"host evil.example is not allowed; start kubesmith with --allowed-host evil.example",
                "body of {host}"
            );
        }
    }

    #[tokio::test]
    async fn host_that_the_flag_rejects_gets_403_without_the_advice() {
        let cases = [
            ("localhost.:8820", "host localhost. is not allowed"),
            ("localhost:abc", "host localhost:abc is not allowed"),
            ("", "the Host header has no host name"),
            (":8820", "the Host header has no host name"),
        ];
        for (host, text) in cases {
            let request = request_with(Method::GET, "/healthz", &[(HOST, host)]);
            let reply = send_request(router(&[], test_context()), request).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "status of '{host}'");
            assert_eq!(reply.body, text.as_bytes(), "body of '{host}'");
        }
    }

    #[tokio::test]
    async fn host_check_covers_the_api_the_frontend_and_unknown_paths() {
        for uri in [
            "/api/app-info",
            "/api/missing",
            "/",
            "/servers/prod",
            "/version",
        ] {
            let request = request_with(Method::GET, uri, &[(HOST, "evil.example:8820")]);
            let reply = send_request(fixture_router(), request).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "status of {uri}");
        }
    }

    #[tokio::test]
    async fn allowed_host_reaches_the_routes() {
        let allowed = vec!["kube.lan".to_owned()];
        let request = request_with(Method::GET, "/api/app-info", &[(HOST, "kube.lan:8820")]);
        let reply = send_request(router(&allowed, test_context()), request).await;
        assert_eq!(reply.status, StatusCode::OK);

        let request = request_with(Method::GET, "/api/app-info", &[(HOST, "other.lan:8820")]);
        let reply = send_request(router(&allowed, test_context()), request).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn request_without_host_reaches_the_routes() {
        let reply = send_request(write_router(), request(Method::POST, WRITE_PATH)).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, b"written");
    }

    #[tokio::test]
    async fn host_check_runs_before_the_cross_origin_check() {
        let request = request_with(
            Method::POST,
            WRITE_PATH,
            &[(HOST, "evil.example"), (SEC_FETCH_SITE, "cross-site")],
        );
        let reply = send_request(write_router(), request).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
        assert!(reply.body.starts_with(b"host evil.example is not allowed"));
    }

    #[tokio::test]
    async fn cross_site_and_same_site_writes_get_403() {
        for site in ["cross-site", "same-site"] {
            let reply = write_from(&[(SEC_FETCH_SITE, site)]).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "status of {site}");
            assert!(reply.body.is_empty(), "body of {site}");
        }
    }

    #[tokio::test]
    async fn same_origin_and_user_started_writes_pass() {
        for site in ["same-origin", "none"] {
            let reply = write_from(&[(SEC_FETCH_SITE, site)]).await;
            assert_eq!(reply.status, StatusCode::OK, "status of {site}");
            assert_eq!(reply.body, b"written", "body of {site}");
        }
    }

    #[tokio::test]
    async fn write_with_an_origin_of_another_host_gets_403() {
        for origin in [
            "http://evil.example",
            "http://localhost:9999",
            "http://localhost",
            "null",
        ] {
            let reply = write_from(&[(ORIGIN, origin)]).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "status of {origin}");
        }
    }

    #[tokio::test]
    async fn write_with_the_origin_of_the_host_passes() {
        let reply = write_from(&[(ORIGIN, "http://localhost:8820")]).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, b"written");
    }

    #[tokio::test]
    async fn write_without_fetch_metadata_and_origin_passes() {
        let reply = write_from(&[]).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, b"written");
    }

    #[tokio::test]
    async fn cross_site_write_to_an_api_route_gets_403() {
        let request = request_with(
            Method::POST,
            "/api/app-info",
            &[(HOST, "localhost:8820"), (SEC_FETCH_SITE, "cross-site")],
        );
        let reply = send_request(router(&[], test_context()), request).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn cross_site_read_passes_without_cors_headers() {
        let request = request_with(
            Method::GET,
            "/api/app-info",
            &[
                (HOST, "localhost:8820"),
                (ORIGIN, "https://evil.example"),
                (SEC_FETCH_SITE, "cross-site"),
            ],
        );
        let reply = send_request(router(&[], test_context()), request).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(cors_headers(&reply), Vec::<String>::new());
    }

    #[tokio::test]
    async fn preflight_and_rejected_requests_have_no_cors_headers() {
        let preflight = request_with(
            Method::OPTIONS,
            "/api/app-info",
            &[
                (HOST, "localhost:8820"),
                (ORIGIN, "https://evil.example"),
                (
                    HeaderName::from_static("access-control-request-method"),
                    "POST",
                ),
            ],
        );
        let reply = send_request(router(&[], test_context()), preflight).await;
        assert_eq!(cors_headers(&reply), Vec::<String>::new(), "preflight");

        let reply = write_from(&[(SEC_FETCH_SITE, "cross-site")]).await;
        assert_eq!(cors_headers(&reply), Vec::<String>::new(), "rejected write");
    }

    #[tokio::test]
    async fn each_error_kind_maps_to_its_status_and_the_error_json() {
        let cases = [
            (AppErrorKind::NotFound, StatusCode::NOT_FOUND),
            (AppErrorKind::InvalidInput, StatusCode::BAD_REQUEST),
            (AppErrorKind::Io, StatusCode::INTERNAL_SERVER_ERROR),
            (AppErrorKind::Internal, StatusCode::INTERNAL_SERVER_ERROR),
        ];
        for (kind, status) in cases {
            let error = AppError::new(kind, "context dev is missing");
            let expected = serde_json::to_vec(&error).expect("AppError serializes");
            let reply = read(HttpError::from(error).into_response()).await;
            assert_eq!(reply.status, status, "status of {kind}");
            assert_eq!(reply.header(CONTENT_TYPE), Some("application/json"));
            assert_eq!(reply.body, expected, "body of {kind}");
        }
    }
}
