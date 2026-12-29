use super::*;

use std::time::Duration;

use kubesmith_app::commands::{SettingsContext, WorkspaceChangesArgs, WorkspaceReadScope};
use kubesmith_app::workspace::{
    LocalInputs, MonitorState, OwnerStart, StartupState, WorkspaceOwner,
};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::schema::Language;
use serde_json::{Value, json};

struct Browser {
    owner: WorkspaceOwner,
    context: WorkspaceReadContext,
    settings: SettingsContext,
    router: Router,
}

impl Browser {
    async fn new() -> Self {
        let owner = WorkspaceOwner::spawn(
            OwnerStart::Browser {
                settings: test_settings(),
            },
            10,
            || panic!("browser startup takes no materialization timestamp"),
        )
        .unwrap();
        let cache = owner.cache();
        let context = WorkspaceReadContext::new(cache.clone(), WorkspaceReadScope::Browser);
        let settings = SettingsContext::new(owner.submission());
        let router = router(&[], BrowserWorkspace::new(owner.submission()).unwrap());
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let snapshot = cache.snapshot();
                if snapshot.startup == StartupState::BrowserEmpty {
                    assert_eq!(snapshot.monitor, MonitorState::Off);
                    assert!(snapshot.projection.sources.is_empty());
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        Self {
            owner,
            context,
            settings,
            router,
        }
    }

    async fn send(&self, method: Method, path: &str) -> Reply {
        send_request(self.router.clone(), request(method, path)).await
    }

    async fn send_json(&self, path: &str, value: Value) -> Reply {
        let request = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header(HOST, "localhost:8820")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string()))
            .unwrap();
        send_request(self.router.clone(), request).await
    }
}

fn assert_json(reply: &Reply, status: StatusCode) -> Value {
    assert_eq!(reply.status, status);
    assert_eq!(reply.header(CONTENT_TYPE), Some("application/json"));
    assert_eq!(reply.header(CACHE_CONTROL), Some("no-store"));
    assert!(cors_headers(reply).is_empty());
    serde_json::from_slice(&reply.body).unwrap()
}

const SNAPSHOT: &str = "/api/workspace/snapshot";
const CHANGES: &str = "/api/workspace/changes";
const SETTINGS: &str = "/api/workspace/settings";

#[tokio::test]
async fn read_routes_match_commands_and_share_independent_cursors() {
    let fixture = Browser::new().await;
    let snapshot = commands::workspace_snapshot(&fixture.context).unwrap();
    let expected = serde_json::to_value(&snapshot).unwrap();
    for _ in 0..2 {
        assert_eq!(
            assert_json(&fixture.send(Method::GET, SNAPSHOT).await, StatusCode::OK),
            expected
        );
    }
    let id = snapshot.workspace_id;
    for (cursor, resync) in [
        ("0", false),
        (&*snapshot.cursor, false),
        ("9007199254740993", true),
        ("18446744073709551615", true),
    ] {
        let uri = format!("{CHANGES}?workspaceId={id}&cursor={cursor}");
        let result = commands::workspace_changes(
            &fixture.context,
            WorkspaceChangesArgs {
                workspace_id: id.clone(),
                cursor: cursor.to_owned(),
            },
        )
        .unwrap();
        for _ in 0..2 {
            let reply = fixture.send(Method::GET, &uri).await;
            let value = assert_json(&reply, StatusCode::OK);
            assert_eq!(value, serde_json::to_value(&result).unwrap());
            assert_eq!(value["cursor"], snapshot.cursor);
            assert_eq!(value["resyncRequired"], resync);
            assert_eq!(
                value["batches"].as_array().unwrap().is_empty(),
                cursor != "0"
            );
        }
    }
    let uri = format!("{CHANGES}?%77orkspaceId=other+token%26%3D%2B%25%C3%B6&%63ursor=%30");
    let reply = fixture.send(Method::GET, &uri).await;
    assert_eq!(
        assert_json(&reply, StatusCode::OK),
        json!({
            "workspaceId": id, "cursor": snapshot.cursor, "resyncRequired": true, "batches": []
        })
    );
    fixture.owner.join().unwrap();
}

#[tokio::test]
async fn settings_routes_use_the_owner_revision_and_no_store_contract() {
    let fixture = Browser::new().await;
    let detail = fixture.settings.detail().unwrap();
    let detail_value = serde_json::to_value(detail.wait().unwrap()).unwrap();
    let reply = fixture.send(Method::GET, SETTINGS).await;
    assert_eq!(assert_json(&reply, StatusCode::OK), detail_value);

    let revision = reply_body_revision(&reply);
    let cancel = fixture
        .send_json(
            "/api/workspace/settings/cancel",
            json!({"revision": revision}),
        )
        .await;
    assert_eq!(cancel.status, StatusCode::OK);
    assert_eq!(cancel.header(CACHE_CONTROL), Some("no-store"));

    let stale = fixture
        .send_json(
            "/api/workspace/settings/set",
            json!({
                "revision": revision,
                "key": "theme-mode",
                "value": {"kind": "theme", "value": "dark"}
            }),
        )
        .await;
    assert_eq!(stale.status, StatusCode::BAD_REQUEST);
    assert_eq!(stale.header(CACHE_CONTROL), Some("no-store"));

    let malformed = fixture
        .send_json("/api/workspace/settings/apply", json!({"revision": 7}))
        .await;
    let expected = serde_json::to_value(fixture.settings.invalid_input()).unwrap();
    assert_eq!(assert_json(&malformed, StatusCode::BAD_REQUEST), expected);
    fixture.owner.join().unwrap();
}

fn reply_body_revision(reply: &Reply) -> String {
    serde_json::from_slice::<Value>(&reply.body).unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn changes_rejects_malformed_pairs_and_invalid_cursors_without_reflection() {
    let fixture = Browser::new().await;
    let expected =
        serde_json::to_value(commands::workspace_changes_invalid_input(&fixture.context)).unwrap();
    for query in [
        "",
        "?",
        "?cursor=0",
        "?workspaceId=fictional-marker",
        "?workspaceId=fictional-marker&cursor",
        "?workspaceId=fictional-marker&cursor=1&cursor=2",
        "?workspaceId=fictional-marker&cursor=1&%63ursor=2",
        "?workspaceId=fictional-marker&workspaceId=second&cursor=0",
        "?workspaceId=fictional-marker&cursor=1&unknown=0",
        "?workspaceId=fictional-marker&cursor=1&",
        "?workspaceId=fictional-marker%&cursor=0",
        "?workspaceId=fictional-marker%GG&cursor=0",
        "?workspaceId=fictional-marker%FF&cursor=0",
        "?workspaceId=fictional-marker&cursor=%",
        "?workspaceId=&cursor=0",
        "?workspaceId=fictional-marker&cursor=",
        "?workspaceId=fictional-marker&cursor=+0",
        "?workspaceId=fictional-marker&cursor=%2B0",
        "?workspaceId=fictional-marker&cursor=01",
        "?workspaceId=fictional-marker&cursor=-1",
        "?workspaceId=fictional-marker&cursor=18446744073709551616",
    ] {
        let reply = fixture
            .send(Method::GET, &format!("{CHANGES}{query}"))
            .await;
        assert_eq!(
            assert_json(&reply, StatusCode::BAD_REQUEST),
            expected,
            "{query}"
        );
        assert!(!String::from_utf8_lossy(&reply.body).contains("fictional-marker"));
    }
    fixture.owner.join().unwrap();
}

#[tokio::test]
async fn head_keeps_the_get_status_and_headers_for_success_and_both_error_sources() {
    let fixture = Browser::new().await;
    let id = fixture.owner.cache().snapshot().workspace_id().token();
    let changes = format!("{CHANGES}?workspaceId={id}&cursor=0");
    let semantic = format!("{CHANGES}?workspaceId={id}&cursor=01");
    for (path, status) in [
        (SNAPSHOT, StatusCode::OK),
        (&*changes, StatusCode::OK),
        (CHANGES, StatusCode::BAD_REQUEST),
        (&*semantic, StatusCode::BAD_REQUEST),
    ] {
        let get = fixture.send(Method::GET, path).await;
        let head = fixture.send(Method::HEAD, path).await;
        assert_json(&get, status);
        assert_eq!(head.status, get.status);
        assert_eq!(head.headers, get.headers);
        assert!(head.body.is_empty());
    }
    fixture.owner.join().unwrap();
}

#[tokio::test]
async fn earlier_rejections_and_unregistered_actions_keep_their_contracts() {
    let fixture = Browser::new().await;
    let baseline = fixture.owner.cache().snapshot().cursor;
    for path in [SNAPSHOT, CHANGES] {
        let host_rejection = send_request(
            fixture.router.clone(),
            request_with(Method::GET, path, &[(HOST, "other.example")]),
        )
        .await;
        assert_eq!(host_rejection.status, StatusCode::FORBIDDEN);
        assert_eq!(
            host_rejection.header(CONTENT_TYPE),
            Some("text/plain; charset=utf-8")
        );
        assert!(host_rejection.header(CACHE_CONTROL).is_none());
        assert!(cors_headers(&host_rejection).is_empty());
        assert!(
            String::from_utf8_lossy(&host_rejection.body)
                .contains("host other.example is not allowed")
        );

        let origin_rejection = send_request(
            fixture.router.clone(),
            request_with(
                Method::POST,
                path,
                &[(HOST, "localhost:8820"), (ORIGIN, "http://other.example")],
            ),
        )
        .await;
        assert_eq!(origin_rejection.status, StatusCode::FORBIDDEN);
        assert!(origin_rejection.header(CONTENT_TYPE).is_none());
        assert!(origin_rejection.header(CACHE_CONTROL).is_none());
        assert!(origin_rejection.body.is_empty());
        assert!(cors_headers(&origin_rejection).is_empty());

        let method_rejection = send_request(
            fixture.router.clone(),
            request_with(
                Method::POST,
                path,
                &[(HOST, "localhost:8820"), (ORIGIN, "http://localhost:8820")],
            ),
        )
        .await;
        assert_eq!(method_rejection.status, StatusCode::METHOD_NOT_ALLOWED);
        assert!(method_rejection.header(CONTENT_TYPE).is_none());
        assert!(method_rejection.header(CACHE_CONTROL).is_none());
        assert!(method_rejection.body.is_empty());
        assert!(cors_headers(&method_rejection).is_empty());
    }
    for path in [
        "open", "save", "edit", "export", "reveal", "refresh", "cancel",
    ] {
        let path = format!("/api/workspace/{path}");
        for method in [Method::GET, Method::POST] {
            let reply = fixture.send(method, &path).await;
            assert_eq!(reply.status, StatusCode::NOT_FOUND);
            assert_eq!(reply.header(CONTENT_TYPE), Some("application/json"));
            assert!(reply.header(CACHE_CONTROL).is_none());
            assert_eq!(
                serde_json::from_slice::<Value>(&reply.body).unwrap()["kind"],
                "not-found"
            );
        }
    }
    assert_eq!(fixture.owner.cache().snapshot().cursor, baseline);
    fixture.owner.join().unwrap();
}

#[tokio::test]
async fn pinned_browser_scope_refuses_local_cache_and_maps_internal_error() {
    let owner = WorkspaceOwner::spawn(
        OwnerStart::LoadedLocal {
            settings: test_settings(),
            inputs: LocalInputs::default(),
        },
        10,
        || UnixTime(0),
    )
    .unwrap();
    let context = WorkspaceReadContext::new(owner.cache(), WorkspaceReadScope::Browser);
    assert!(BrowserWorkspace::new(owner.submission()).is_err());
    let router = Router::new().nest("/api", workspace::routes(context));
    let id = owner.cache().snapshot().workspace_id().token();
    let changes = format!("{CHANGES}?workspaceId={id}&cursor=0");
    for uri in [SNAPSHOT, &*changes] {
        let reply = send_request(router.clone(), request(Method::GET, uri)).await;
        assert_eq!(
            assert_json(&reply, StatusCode::INTERNAL_SERVER_ERROR)["kind"],
            "internal"
        );
    }
    owner.join().unwrap();
}

#[tokio::test]
async fn syntactic_rejection_uses_the_cached_requested_language() {
    use kubesmith_core::settings::{self, Overrides, Platform, SearchEnv};

    let search = SearchEnv {
        system_folder: None,
        ..SearchEnv::new(Platform::Unix)
    };
    for language in Language::ALL {
        let settings =
            settings::load(&search, Overrides::default().with_language(language)).unwrap();
        let owner =
            WorkspaceOwner::spawn(OwnerStart::Browser { settings }, 1, || UnixTime(0)).unwrap();
        let cache = owner.cache();
        tokio::time::timeout(Duration::from_secs(5), async {
            while cache.snapshot().startup != StartupState::BrowserEmpty {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        let context = WorkspaceReadContext::new(cache, WorkspaceReadScope::Browser);
        let expected =
            serde_json::to_value(commands::workspace_changes_invalid_input(&context)).unwrap();
        let response = send_request(
            router(&[], BrowserWorkspace::new(owner.submission()).unwrap()),
            request(Method::GET, CHANGES),
        )
        .await;
        assert_eq!(assert_json(&response, StatusCode::BAD_REQUEST), expected);
        owner.join().unwrap();
    }
}
