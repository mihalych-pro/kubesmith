use super::*;

mod context_editor;
mod user_editor;
mod yaml_editor;

use axum::http::header::{CONTENT_DISPOSITION, CONTENT_LENGTH};
use kubesmith_app::workspace::{OwnerStart, StartupState, WorkspaceOwner};
use kubesmith_core::inspect::time::UnixTime;
use serde_json::{Value, json};
use std::time::Duration;

const UPLOAD: &str = "/api/workspace/upload";
const DOWNLOAD: &str = "/api/workspace/download";
const REMOVE: &str = "/api/workspace/remove";
const SNAPSHOT: &str = "/api/workspace/snapshot";
const MULTIPART: &str = "multipart/form-data; boundary=FormBoundary";
const CONFIG: &str = "apiVersion: v1\r\nkind: Config\r\nusers:\r\n- name: visitor\r\n  user: {token: FICTIONAL_TOKEN}\r\n# hello\r\n";

fn post_body(path: &str, media: &str, body: impl Into<Body>) -> Request<Body> {
    Request::post(path)
        .header(HOST, "localhost:8820")
        .header(ORIGIN, "http://localhost:8820")
        .header(CONTENT_TYPE, media)
        .body(body.into())
        .unwrap()
}

fn multipart(metadata: &str, file: &str) -> String {
    format!(
        "--FormBoundary\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\r\n{metadata}\r\n\
        --FormBoundary\r\nContent-Disposition: form-data; name=\"file\"; filename=\"upload.bin\"\r\n\
        Content-Type: application/octet-stream\r\n\r\n{file}\r\n--FormBoundary--\r\n"
    )
}

fn json_reply(reply: Reply, status: StatusCode) -> Value {
    assert_eq!(reply.status, status);
    assert_eq!(reply.header(CONTENT_TYPE), Some("application/json"));
    assert_eq!(reply.header(CACHE_CONTROL), Some("no-store"));
    assert!(reply.header(CONTENT_DISPOSITION).is_none());
    assert!(cors_headers(&reply).is_empty());
    assert!(!String::from_utf8_lossy(&reply.body).contains("FICTIONAL_TOKEN"));
    serde_json::from_slice(&reply.body).unwrap()
}

struct Browser {
    owner: WorkspaceOwner,
    router: Router,
    metadata: String,
}

impl Browser {
    async fn new() -> Self {
        let owner = WorkspaceOwner::spawn(
            OwnerStart::Browser {
                settings: test_settings(),
            },
            10,
            || UnixTime(0),
        )
        .unwrap();
        let cache = owner.cache();
        tokio::time::timeout(Duration::from_secs(5), async {
            while cache.snapshot().startup != StartupState::BrowserEmpty {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let router = router(&[], BrowserWorkspace::new(owner.submission()).unwrap());
        let metadata = json!({
            "workspaceId":cache.snapshot().workspace_id().token(),
            "displayName":"hello café.yaml",
            "acknowledgeShared":true
        })
        .to_string();
        Self {
            owner,
            router,
            metadata,
        }
    }

    async fn snapshot(&self) -> Value {
        json_reply(
            send_request(self.router.clone(), request(Method::GET, SNAPSHOT)).await,
            StatusCode::OK,
        )
    }

    async fn post(&self, path: &str, args: &Value) -> Reply {
        send_request(
            self.router.clone(),
            post_body(path, "application/json", args.to_string()),
        )
        .await
    }

    async fn upload(&self, contents: &str) -> Value {
        let request = post_body(UPLOAD, MULTIPART, multipart(&self.metadata, contents));
        let id = json_reply(
            send_request(self.router.clone(), request).await,
            StatusCode::OK,
        );
        let snap = self.snapshot().await;
        let doc = snap["documents"].as_array().unwrap().last().unwrap();
        assert_eq!(doc["id"], id);
        json!({
            "documentId":id, "revision":doc["revision"], "mode":"full",
            "filename":"dir/..\\café 100%\r\nX-Injection:.yaml"
        })
    }

    async fn invalid(&self, request: Request<Body>, status: StatusCode) {
        let reply = send_request(self.router.clone(), request).await;
        assert_eq!(json_reply(reply, status)["kind"], "invalid-input");
    }
}

#[tokio::test]
async fn shared_upload_download_and_removal_publish_before_reply() {
    let browser = Browser::new().await;
    let mut args = browser.upload(CONFIG).await;
    let snapshot = browser.snapshot().await;
    assert_eq!(snapshot["documents"][0]["displayName"], "hello café.yaml");
    for mode in ["redacted", "full"] {
        args["mode"] = json!(mode);
        let reply = browser.post(DOWNLOAD, &args).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert!(cors_headers(&reply).is_empty());
        assert_eq!(reply.header(CONTENT_TYPE), Some("application/octet-stream"));
        assert_eq!(reply.header(CACHE_CONTROL), Some("no-store"));
        assert_eq!(
            reply
                .header(CONTENT_LENGTH)
                .unwrap()
                .parse::<usize>()
                .unwrap(),
            reply.body.len()
        );
        assert_eq!(
            reply.header(CONTENT_DISPOSITION),
            Some(
                "attachment; filename=\"config.yaml\"; filename*=UTF-8''caf%C3%A9%20100%25X-Injection.yaml"
            )
        );
        assert!(!reply.headers.contains_key("x-injection"));
        if mode == "full" {
            assert!(reply.body == CONFIG.as_bytes());
        } else {
            let text = std::str::from_utf8(&reply.body).unwrap();
            assert!(text.contains("# hello"));
            assert!(text.contains(kubesmith_core::inspect::secrets::PLACEHOLDER));
            assert!(!text.contains("FICTIONAL_TOKEN"));
        }
    }
    let mut remove = json!({"documentId":args["documentId"],"revision":args["revision"]});
    for consent in [None, Some(false)] {
        if let Some(flag) = consent {
            remove["confirmForEveryone"] = json!(flag);
        }
        json_reply(browser.post(REMOVE, &remove).await, StatusCode::BAD_REQUEST);
    }
    assert_eq!(browser.snapshot().await, snapshot);
    remove["confirmForEveryone"] = json!(true);
    assert_eq!(
        json_reply(browser.post(REMOVE, &remove).await, StatusCode::OK),
        args["documentId"]
    );
    assert_eq!(browser.snapshot().await["documents"], json!([]));
    json_reply(browser.post(DOWNLOAD, &args).await, StatusCode::NOT_FOUND);
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn validation_review_binds_exact_mode_revision_and_count() {
    let browser = Browser::new().await;
    let input = format!("{CONFIG}current-context: dangling\r\n");
    let mut args = browser.upload(&input).await;
    let review = json_reply(browser.post(DOWNLOAD, &args).await, StatusCode::OK);
    let count = review["errorCount"].as_u64().unwrap();
    assert!(count > 0);
    assert_eq!(
        review,
        json!({
            "documentId":args["documentId"],"revision":args["revision"],"mode":"full","errorCount":count
        })
    );
    args["acknowledgement"] = review.clone();
    for (field, invalid) in [
        ("mode", json!("redacted")),
        ("revision", json!("999")),
        ("errorCount", json!(count + 1)),
        ("mode", json!({"full":null})),
    ] {
        args["acknowledgement"][field] = invalid;
        json_reply(browser.post(DOWNLOAD, &args).await, StatusCode::BAD_REQUEST);
        args["acknowledgement"] = review.clone();
    }
    let confirmed = browser.post(DOWNLOAD, &args).await;
    assert_eq!(confirmed.status, StatusCode::OK);
    assert!(confirmed.body == input.as_bytes());
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn malformed_duplicate_and_unconfirmed_fields_leave_the_publication_intact() {
    let browser = Browser::new().await;
    let baseline = browser.snapshot().await;
    let form = multipart(&browser.metadata, CONFIG);
    for broken in [
        form.trim_end_matches("--\r\n").to_owned(),
        form.clone() + "trailing",
        format!("preamble{form}"),
        format!("{form}{form}"),
        form.replace("name=\"metadata\"", "name=\"other\""),
        form.replace(
            "name=\"metadata\"",
            "name=\"file\"; filename=\"upload.bin\"",
        ),
        form.replace(
            "name=\"file\"; filename=\"upload.bin\"",
            "name=\"metadata\"",
        ),
        form.replace("application/octet-stream", "/"),
        form.replace("upload.bin", "FICTIONAL_TOKEN"),
        form.replace("name=\"file\"", "name=\"file\"; name=\"other\""),
        form.replace(
            "Content-Type:",
            "Content-Disposition: form-data; name=\"file\"\r\nContent-Type:",
        ),
        form.replace("\"acknowledgeShared\":true,", ""),
        form.replace("true", "false"),
        form.replace("true", "true,\"acknowledgeShared\":true"),
        form.replace("true", "true,\"path\":\"FICTIONAL_TOKEN\""),
        form.replace(&browser.metadata, "invalid"),
        form.replace(&browser.metadata, &format!("{}{{}}", browser.metadata)),
        form.replace(
            &browser.metadata,
            &json!([baseline["workspaceId"], "demo", true]).to_string(),
        ),
        multipart(&browser.metadata, "unrelated: FICTIONAL_TOKEN\n"),
    ] {
        browser
            .invalid(
                post_body(UPLOAD, MULTIPART, broken),
                StatusCode::BAD_REQUEST,
            )
            .await;
    }
    for media in [
        "multipart/form-data",
        "multipart/form-data; boundary=",
        "text/plain; boundary=FormBoundary",
        "multipart/form-data; boundary=FormBoundary; boundary=another",
    ] {
        browser
            .invalid(
                post_body(UPLOAD, media, form.clone()),
                StatusCode::BAD_REQUEST,
            )
            .await;
    }
    let mut short = post_body(UPLOAD, MULTIPART, form.clone());
    short
        .headers_mut()
        .insert(CONTENT_LENGTH, (form.len() + 1).into());
    browser.invalid(short, StatusCode::BAD_REQUEST).await;
    assert_eq!(browser.snapshot().await, baseline);
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn json_requires_objects_no_duplicates_and_explicit_string_mode() {
    let browser = Browser::new().await;
    let args = browser.upload(CONFIG).await;
    let snapshot = browser.snapshot().await;
    let mut remove = json!({"documentId":args["documentId"], "revision":args["revision"], "confirmForEveryone":true});
    for (path, data) in [(DOWNLOAD, &args), (REMOVE, &remove)] {
        let wire = data.to_string();
        for malformed in [
            format!("{wire}{{}}"),
            wire.replace(
                "\"documentId\":",
                "\"path\":\"FICTIONAL_TOKEN\",\"documentId\":",
            ),
            wire.replace("\"revision\":", "\"revision\":\"1\",\"revision\":"),
            wire.replace("\"sequence\":", "\"sequence\":\"1\",\"sequence\":"),
            wire.replace(
                "\"sequence\":",
                "\"path\":\"FICTIONAL_TOKEN\",\"sequence\":",
            ),
            wire.replace(
                &args["documentId"].to_string(),
                &json!([
                    args["documentId"]["workspaceId"],
                    args["documentId"]["sequence"]
                ])
                .to_string(),
            ),
        ] {
            browser
                .invalid(
                    post_body(path, "application/json", malformed),
                    StatusCode::BAD_REQUEST,
                )
                .await;
        }
        browser
            .invalid(
                post_body(path, "text/plain", wire.clone()),
                StatusCode::BAD_REQUEST,
            )
            .await;
        let mut duplicate = post_body(path, "application/json", wire);
        duplicate
            .headers_mut()
            .append(CONTENT_TYPE, "application/json".parse().unwrap());
        browser.invalid(duplicate, StatusCode::BAD_REQUEST).await;
    }
    let mut no_mode = args.clone();
    no_mode.as_object_mut().unwrap().remove("mode");
    json_reply(
        browser.post(DOWNLOAD, &no_mode).await,
        StatusCode::BAD_REQUEST,
    );
    no_mode["mode"] = json!({"full":null});
    json_reply(
        browser.post(DOWNLOAD, &no_mode).await,
        StatusCode::BAD_REQUEST,
    );
    remove["revision"] = json!("01");
    json_reply(browser.post(REMOVE, &remove).await, StatusCode::BAD_REQUEST);
    assert_eq!(browser.snapshot().await, snapshot);
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn size_limits_apply_before_and_during_reads() {
    let browser = Browser::new().await;
    let baseline = browser.snapshot().await;
    let file_limit = 5 * 1024 * 1024;
    for (path, media, limit) in [
        (UPLOAD, MULTIPART, file_limit + 16 * 1024),
        (REMOVE, "application/json", 8192),
        (DOWNLOAD, "application/json", 8192),
    ] {
        let mut declared = post_body(path, media, Body::empty());
        declared
            .headers_mut()
            .insert(CONTENT_LENGTH, (limit + 1).into());
        browser
            .invalid(declared, StatusCode::PAYLOAD_TOO_LARGE)
            .await;
        browser
            .invalid(
                post_body(path, media, vec![b' '; limit + 1]),
                StatusCode::PAYLOAD_TOO_LARGE,
            )
            .await;
    }
    for form in [
        multipart(
            &format!(
                "{}{}",
                browser.metadata,
                " ".repeat(8193 - browser.metadata.len())
            ),
            CONFIG,
        ),
        multipart(&browser.metadata, &" ".repeat(file_limit + 1)),
    ] {
        browser
            .invalid(
                post_body(UPLOAD, MULTIPART, form),
                StatusCode::PAYLOAD_TOO_LARGE,
            )
            .await;
    }
    assert_eq!(browser.snapshot().await, baseline);
    let form = multipart(
        &format!(
            "{}{}",
            browser.metadata,
            " ".repeat(8192 - browser.metadata.len())
        ),
        &format!("#{}", "x".repeat(file_limit - 1)),
    );
    let request = post_body(
        UPLOAD,
        "multipart/form-data; boundary=\"FormBoundary\"",
        form,
    );
    json_reply(
        send_request(browser.router.clone(), request).await,
        StatusCode::OK,
    );
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn host_origin_and_method_checks_run_before_transfer_handlers() {
    let browser = Browser::new().await;
    for path in [UPLOAD, REMOVE, DOWNLOAD] {
        for headers in [
            vec![(HOST, "bad.example")],
            vec![(HOST, "localhost"), (ORIGIN, "https://another.example")],
            vec![(SEC_FETCH_SITE, "cross-site")],
        ] {
            let request = request_with(Method::POST, path, &headers);
            let reply = send_request(browser.router.clone(), request).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN);
            assert!(reply.header(CACHE_CONTROL).is_none());
            assert!(cors_headers(&reply).is_empty());
        }
        for method in [Method::GET, Method::HEAD, Method::OPTIONS, Method::DELETE] {
            let reply = send_request(browser.router.clone(), request(method, path)).await;
            assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
            assert!(reply.header(CACHE_CONTROL).is_none());
            assert!(cors_headers(&reply).is_empty());
        }
    }
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn slow_downloads_hold_slots_until_the_last_buffer_is_released() {
    let browser = Browser::new().await;
    let args = browser.upload(CONFIG).await;
    let mut held = Vec::new();
    for _ in 0..transfer::ACTIVE_LIMIT {
        let request = post_body(DOWNLOAD, "application/json", args.to_string());
        let reply = browser.router.clone().oneshot(request).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let debug = format!("{reply:?}");
        assert!(!debug.contains("FICTIONAL_TOKEN") && !debug.contains("X-Injection"));
        held.push(reply);
    }
    let reject = browser.post(REMOVE, &args).await;
    assert_eq!(
        json_reply(reject, StatusCode::SERVICE_UNAVAILABLE)["kind"],
        "internal"
    );
    assert_eq!(
        browser.snapshot().await["documents"][0]["id"],
        args["documentId"]
    );
    held.pop();
    let reply = browser.post(DOWNLOAD, &args).await;
    assert_eq!(reply.status, StatusCode::OK);
    drop(held);
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn server_storage_shares_the_transfer_boundary_and_keeps_cache_reads_live() {
    const STORAGE: &str = "/api/workspace/storage";
    let browser = Browser::new().await;
    let baseline = browser.snapshot().await;
    let catalog = || send_request(browser.router.clone(), request(Method::GET, STORAGE));
    let unavailable = json_reply(catalog().await, StatusCode::OK);
    assert_eq!(
        unavailable,
        json!({"workspaceId":baseline["workspaceId"],"folders":[],"files":[],"bindings":[],"writable":false})
    );
    browser
        .invalid(
            request(Method::GET, "/api/workspace/storage?file=FICTIONAL_TOKEN"),
            StatusCode::BAD_REQUEST,
        )
        .await;
    let mut invalid = request(Method::GET, STORAGE);
    *invalid.body_mut() = Body::from("FICTIONAL_TOKEN");
    browser
        .invalid(invalid, StatusCode::PAYLOAD_TOO_LARGE)
        .await;
    let denied = request_with(Method::GET, STORAGE, &[(HOST, "bad.example")]);
    assert_eq!(
        send_request(browser.router.clone(), denied).await.status,
        StatusCode::FORBIDDEN
    );
    let mut slots = Vec::new();
    for _ in 0..transfer::ACTIVE_LIMIT {
        slots.push(
            browser
                .router
                .clone()
                .oneshot(request(Method::GET, STORAGE))
                .await
                .unwrap(),
        );
    }
    json_reply(catalog().await, StatusCode::SERVICE_UNAVAILABLE);
    for operation in ["open", "review", "save"] {
        let path = format!("{STORAGE}/{operation}");
        json_reply(
            browser.post(&path, &json!({})).await,
            StatusCode::SERVICE_UNAVAILABLE,
        );
    }
    assert_eq!(browser.snapshot().await, baseline);
    drop(slots);
    for operation in ["open", "review", "save"] {
        let path = format!("{STORAGE}/{operation}");
        for headers in [
            vec![(HOST, "bad.example")],
            vec![(HOST, "localhost"), (ORIGIN, "https://another.example")],
            vec![(SEC_FETCH_SITE, "cross-site")],
        ] {
            let denied = request_with(Method::POST, &path, &headers);
            assert_eq!(
                send_request(browser.router.clone(), denied).await.status,
                StatusCode::FORBIDDEN
            );
        }
        let wrong_method = request(Method::GET, &path);
        assert_eq!(
            send_request(browser.router.clone(), wrong_method)
                .await
                .status,
            StatusCode::METHOD_NOT_ALLOWED
        );
        for body in ["{}", "[]", "{\"fileId\":\"FICTIONAL_TOKEN\"}", "invalid"] {
            browser
                .invalid(
                    post_body(&path, "application/json", body),
                    StatusCode::BAD_REQUEST,
                )
                .await;
        }
        browser
            .invalid(
                post_body(&path, "application/json", " ".repeat(8193)),
                StatusCode::PAYLOAD_TOO_LARGE,
            )
            .await;
    }
    assert_eq!(browser.snapshot().await, baseline);
    browser.owner.join().unwrap();
}

const DETAIL: &str = "/api/workspace/cluster/detail";
const APPLY: &str = "/api/workspace/cluster/apply";
const UNDO: &str = "/api/workspace/cluster/undo";
const REDO: &str = "/api/workspace/cluster/redo";

#[tokio::test]
async fn cluster_editor_shared_detail_apply_undo_and_redo() {
    let browser = Browser::new().await;
    let original = "kind: Config\nclusters:\n- name: first\n  cluster:\n    server: https://example.invalid/?FICTIONAL_TOKEN\n    certificate-authority: /private/FICTIONAL_TOKEN\n";
    let mut download = browser.upload(original).await;
    let id = &download["documentId"];
    let mut history = json!({"subject":{"id":id,"revision":"1"}});
    let entry = json!({"workspaceId":id["workspaceId"],"documentId":id,"revision":"1","kind":"cluster","index":0});
    let detail = json!({"subject":history["subject"],"entry":entry});
    let initial = browser.snapshot().await;
    let fields = json_reply(browser.post(DETAIL, &detail).await, StatusCode::OK);
    assert_eq!(fields["server"]["kind"], "protected");
    assert_eq!(fields["certificateAuthority"]["kind"], "protected");
    assert_eq!(initial, browser.snapshot().await);
    let change = json!({"subject":history["subject"],"target":{"kind":"existing","entry":entry},
        "draft":{"name":{"kind":"set","value":"second"},"disableCompression":{"kind":"set","value":false}}});
    let applied = json_reply(browser.post(APPLY, &change).await, StatusCode::OK);
    assert_eq!(applied["entry"]["revision"], "2");
    assert_eq!(browser.snapshot().await["documents"][0]["revision"], "2");
    for (route, args) in [(APPLY, &change), (DETAIL, &detail), (UNDO, &history)] {
        json_reply(browser.post(route, args).await, StatusCode::BAD_REQUEST);
    }
    history["subject"]["revision"] = json!("2");
    let undo = json_reply(browser.post(UNDO, &history).await, StatusCode::OK);
    assert_eq!(undo["canRedo"], true);
    download["revision"] = undo["subject"]["revision"].clone();
    assert!(browser.post(DOWNLOAD, &download).await.body == original.as_bytes());
    json_reply(browser.post(REDO, &history).await, StatusCode::BAD_REQUEST);
    history["subject"] = undo["subject"].clone();
    let redo = json_reply(browser.post(REDO, &history).await, StatusCode::OK);
    assert_eq!(redo["canUndo"], true);
    assert_eq!(redo["subject"]["revision"], "4");
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn cluster_editor_rejects_malformed_requests_before_mutation() {
    let browser = Browser::new().await;
    let download = browser.upload(CONFIG).await;
    let id = &download["documentId"];
    let subject = json!({"id":id, "revision":"1"});
    let args = json!({"subject":subject,"target":{"kind":"new"},
        "draft":{"name":{"kind":"set","value":"first"},"server":{"kind":"set","value":"https://example.invalid"}}});
    let initial = browser.snapshot().await;
    for (field, invalid) in [
        ("subject", json!([id, "1"])),
        (
            "subject",
            json!({"id":[id["workspaceId"],id["sequence"]],"revision":"1"}),
        ),
        ("subject", json!({"id":id,"revision":1})),
        ("subject", json!({"id":"catalog","revision":"1"})),
        ("draft", json!([])),
        ("draft", json!({"raw":"FICTIONAL_TOKEN"})),
        ("confirmation", json!(["FICTIONAL_TOKEN", []])),
        (
            "confirmation",
            json!({"ticket":"FICTIONAL_TOKEN","effects":[{"server":null}]}),
        ),
        ("path", json!("/private/FICTIONAL_TOKEN")),
    ] {
        let mut malformed = args.clone();
        malformed[field] = invalid;
        json_reply(
            browser.post(APPLY, &malformed).await,
            StatusCode::BAD_REQUEST,
        );
    }
    let dup = format!(r#"{{"draft":{{}},{}"#, &args.to_string()[1..]);
    browser
        .invalid(
            post_body(APPLY, "application/json", dup),
            StatusCode::BAD_REQUEST,
        )
        .await;
    for route in [DETAIL, APPLY, UNDO, REDO] {
        let mut foreign = post_body(route, "application/json", args.to_string());
        foreign
            .headers_mut()
            .insert(ORIGIN, "https://foreign.invalid".parse().unwrap());
        assert_eq!(
            send_request(browser.router.clone(), foreign).await.status,
            StatusCode::FORBIDDEN
        );
        browser
            .invalid(
                post_body(
                    &format!("{route}?path=x"),
                    "application/json",
                    args.to_string(),
                ),
                StatusCode::BAD_REQUEST,
            )
            .await;
        let limit = if route == APPLY {
            8 * 1024 * 1024
        } else {
            8192
        };
        let mut declared = post_body(route, "application/json", args.to_string());
        declared
            .headers_mut()
            .insert(CONTENT_LENGTH, (limit + 1).into());
        browser
            .invalid(declared, StatusCode::PAYLOAD_TOO_LARGE)
            .await;
        browser
            .invalid(
                post_body(route, "application/json", vec![b' '; limit + 1]),
                StatusCode::PAYLOAD_TOO_LARGE,
            )
            .await;
    }
    for operation in ["pick_ca", "save", "patch", "reveal"] {
        let path = format!("/api/workspace/cluster/{operation}");
        assert_eq!(
            browser.post(&path, &args).await.status,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(initial, browser.snapshot().await);
    let mut padded = args.to_string().into_bytes();
    padded.resize(8 * 1024 * 1024, b' ');
    let valid = send_request(
        browser.router.clone(),
        post_body(APPLY, "application/json", padded),
    )
    .await;
    assert_eq!(json_reply(valid, StatusCode::OK)["kind"], "applied");
    browser.owner.join().unwrap();
}
