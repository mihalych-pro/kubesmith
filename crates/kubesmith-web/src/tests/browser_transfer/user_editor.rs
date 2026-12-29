use super::*;

const DETAIL: &str = "/api/workspace/user/detail";
const APPLY: &str = "/api/workspace/user/apply";
const INSPECT: &str = "/api/workspace/user/inspect";
const REVEAL: &str = "/api/workspace/user/reveal";
const PRESET: &str = "/api/workspace/user/preset";
const PRESETS: &str = "/api/workspace/user/presets";

const CLAIM: &str = "fictional-user-claim";
const JWT: &str = concat!(
    "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.",
    "eyJzdWIiOiJmaWN0aW9uYWwtdXNlci1jbGFpbSIsImV4cCI6MTgwMDAwMDAwMH0.",
    "ZmljdGlvbmFsLXNpZ25hdHVyZQ"
);

fn contains(reply: &Value, value: &str) -> bool {
    reply.to_string().contains(value)
}

#[tokio::test]
async fn user_editor_disclosure_history_and_revision_are_scoped() {
    let browser = Browser::new().await;
    let original = format!("kind: Config\nusers:\n- name: first\n  user: {{token: {JWT}}}\n");
    let mut download = browser.upload(&original).await;
    let initial = browser.snapshot().await;
    let id = &download["documentId"];
    let subject = json!({"id":id,"revision":download["revision"]});
    let entry = &initial["documents"][0]["entries"]["users"]["rows"][0]["id"];
    let detail = json!({"subject":subject,"entry":entry});
    let fields = json_reply(browser.post(DETAIL, &detail).await, StatusCode::OK);
    assert!(!contains(&fields, JWT));
    assert!(!contains(&fields, CLAIM));
    let wrong_scope = json!({"subject":subject,"entry":entry,"workspaceId":"foreign-workspace"});
    let refused = json_reply(
        browser.post(DETAIL, &wrong_scope).await,
        StatusCode::BAD_REQUEST,
    );
    assert_eq!(refused["kind"], "invalid-input");
    let mut missing = detail.clone();
    missing["subject"]["id"]["sequence"] = json!("18446744073709551615");
    missing["entry"]["documentId"] = missing["subject"]["id"].clone();
    let refused = json_reply(
        browser.post(DETAIL, &missing).await,
        StatusCode::BAD_REQUEST,
    );
    assert_eq!(refused["kind"], "invalid-input");
    let preset = json!({"subject":subject,"target":{"kind":"existing","entry":entry},
        "preset":{"id":"custom","parameters":[]}});
    let preview = json_reply(browser.post(PRESET, &preset).await, StatusCode::OK);
    assert_eq!(preview["replacesExec"], false);
    let mut inspect = json!({"subject":subject,"entry":entry,
        "inspection":{"kind":"jwt-summary","field":{"kind":"token"}}});
    let summary = json_reply(browser.post(INSPECT, &inspect).await, StatusCode::OK);
    assert_eq!(summary["kind"], "jwt-summary");
    assert_eq!(summary["summary"]["signature"], "unverified");
    assert!(!contains(&summary, JWT));
    assert!(!contains(&summary, CLAIM));
    inspect["inspection"]["kind"] = json!("jwt-payload");
    let payload = json_reply(browser.post(INSPECT, &inspect).await, StatusCode::OK);
    assert_eq!(payload["payload"]["claims"][0]["value"], CLAIM);
    assert!(!contains(&payload, JWT));
    assert!(!contains(&payload, "ZmljdGlvbmFsLXNpZ25hdHVyZQ"));
    let reveal = json!({"subject":subject,"entry":entry,"field":{"kind":"token"}});
    let result = json_reply(browser.post(REVEAL, &reveal).await, StatusCode::OK);
    assert_eq!(result["value"], JWT);
    assert_eq!(browser.snapshot().await, initial);

    let changed = json!({"subject":subject,"target":{"kind":"existing","entry":entry},
        "draft":{"text":[{"field":"name","change":{"kind":"set","value":"renamed"}}]}});
    let applied = json_reply(browser.post(APPLY, &changed).await, StatusCode::OK);
    assert_eq!(applied["kind"], "applied");
    for (route, stale) in [(INSPECT, inspect), (REVEAL, reveal), (APPLY, changed)] {
        let error = json_reply(browser.post(route, &stale).await, StatusCode::BAD_REQUEST);
        assert!(!contains(&error, JWT));
        assert!(!contains(&error, CLAIM));
    }
    let peer = browser.snapshot().await;
    assert!(!contains(&peer, CLAIM));
    assert!(!contains(&peer, JWT));
    download["revision"] = applied["entry"]["revision"].clone();
    let latest = browser.post(DOWNLOAD, &download).await;
    assert_eq!(latest.status, StatusCode::OK);
    assert!(String::from_utf8_lossy(&latest.body).contains("name: renamed"));
    let history = json!({"subject":{"id":download["documentId"],"revision":download["revision"]}});
    let undone = json_reply(browser.post(super::UNDO, &history).await, StatusCode::OK);
    download["revision"] = undone["subject"]["revision"].clone();
    assert_eq!(
        browser.post(DOWNLOAD, &download).await.body,
        original.as_bytes()
    );
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn user_editor_reuses_host_gate_and_rejects_unknown_shapes_and_types() {
    let browser = Browser::new().await;
    let initial = browser.snapshot().await;
    for route in [DETAIL, APPLY, INSPECT, REVEAL, PRESET] {
        for headers in [
            vec![(HOST, "foreign.invalid")],
            vec![(HOST, "localhost"), (ORIGIN, "https://foreign.invalid")],
        ] {
            let request = request_with(Method::POST, route, &headers);
            let reply = send_request(browser.router.clone(), request).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN);
            assert!(reply.header(CACHE_CONTROL).is_none());
            assert!(cors_headers(&reply).is_empty());
        }
        for body in [
            format!(r#"{{"path":"{CLAIM}"}}"#),
            format!(r#"{{"subject":{{}},"subject":"{CLAIM}"}}"#),
            format!(r#"[["{CLAIM}"]]"#),
        ] {
            let reply = send_request(
                browser.router.clone(),
                post_body(route, "application/json", body),
            )
            .await;
            let error = json_reply(reply, StatusCode::BAD_REQUEST);
            assert_eq!(error["kind"], "invalid-input");
            assert!(!contains(&error, CLAIM));
        }
    }
    let catalog = send_request(browser.router.clone(), request(Method::GET, PRESETS)).await;
    let presets = json_reply(catalog, StatusCode::OK);
    assert_eq!(presets.as_array().unwrap().len(), 8);
    let picker = browser
        .post("/api/workspace/user/pick-material", &json!({"kind":"key"}))
        .await;
    assert_eq!(picker.status, StatusCode::NOT_FOUND);
    assert_eq!(browser.snapshot().await, initial);
    browser.owner.join().unwrap();
}
