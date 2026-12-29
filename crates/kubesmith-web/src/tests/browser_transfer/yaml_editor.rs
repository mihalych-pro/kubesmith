use super::*;

#[tokio::test]
async fn yaml_editor_scopes_reads_and_rejects_malformed_input() {
    let browser = Browser::new().await;
    let upload = browser.upload(CONFIG).await;
    let subject = json!({"id": upload["documentId"], "revision": upload["revision"]});
    let valid = json!({"subject": subject});
    let view = browser.post("/api/workspace/yaml/view", &valid).await;
    assert_eq!(view.status, StatusCode::OK);
    assert_eq!(view.header(CONTENT_TYPE), Some("application/json"));
    assert_eq!(view.header(CACHE_CONTROL), Some("no-store"));
    let view: Value = serde_json::from_slice(&view.body).unwrap();
    assert_eq!(view["subject"]["id"], subject["id"]);
    assert!(!view["text"].as_str().unwrap().contains("FICTIONAL_TOKEN"));

    let problems = json_reply(
        browser.post("/api/workspace/yaml/problems", &valid).await,
        StatusCode::OK,
    );
    assert_eq!(problems["subject"]["id"], subject["id"]);
    assert!(!problems.to_string().contains("FICTIONAL_TOKEN"));

    let replacement = json!({"subject": subject, "text": "kind: Config\n", "reviewDigest": null});
    let review = json_reply(
        browser
            .post("/api/workspace/yaml/review", &replacement)
            .await,
        StatusCode::OK,
    );
    assert!(review["digest"].is_string());
    let malformed = post_body("/api/workspace/yaml/view", "application/json", "[]");
    browser.invalid(malformed, StatusCode::BAD_REQUEST).await;
    let syntax = json!({"subject": subject, "text": "kind: [\n", "reviewDigest": null});
    let refused = json_reply(
        browser.post("/api/workspace/yaml/apply", &syntax).await,
        StatusCode::BAD_REQUEST,
    );
    assert_eq!(refused["kind"], "invalid-input");
    assert!(!refused.to_string().contains("FICTIONAL_TOKEN"));
    let before = browser.post(DOWNLOAD, &upload).await;
    assert_eq!(before.status, StatusCode::OK);
    assert_eq!(before.body, CONFIG.as_bytes());
    let after = browser.post(DOWNLOAD, &upload).await;
    assert_eq!(after.status, StatusCode::OK);
    assert_eq!(after.body, before.body);
    browser.owner.join().unwrap();
}

#[tokio::test]
async fn yaml_editor_publishes_to_a_second_client_and_refuses_stale_subjects() {
    let browser = Browser::new().await;
    let peer = router(
        &[],
        BrowserWorkspace::new(browser.owner.submission()).unwrap(),
    );
    let upload = browser.upload(CONFIG).await;
    let subject = json!({"id": upload["documentId"], "revision": upload["revision"]});

    let view = send_request(
        peer.clone(),
        post_body(
            "/api/workspace/yaml/view",
            "application/json",
            json!({"subject": subject}).to_string(),
        ),
    )
    .await;
    assert_eq!(view.status, StatusCode::OK);
    assert_eq!(view.header(CONTENT_TYPE), Some("application/json"));
    assert_eq!(view.header(CACHE_CONTROL), Some("no-store"));
    let view: Value = serde_json::from_slice(&view.body).unwrap();
    assert!(!view["text"].as_str().unwrap().contains("FICTIONAL_TOKEN"));

    let changed = json!({
        "subject": subject,
        "text": "apiVersion: v1\nkind: Config\ncurrent-context: dangling\n",
        "reviewDigest": null
    });
    let review = json_reply(
        send_request(
            peer.clone(),
            post_body(
                "/api/workspace/yaml/review",
                "application/json",
                changed.to_string(),
            ),
        )
        .await,
        StatusCode::OK,
    );
    assert!(review["errorCount"].as_u64().unwrap() > 0);
    let refused = send_request(
        peer.clone(),
        post_body(
            "/api/workspace/yaml/apply",
            "application/json",
            json!({
                "subject": subject,
                "text": changed["text"],
                "reviewDigest": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    let applied = json_reply(
        send_request(
            peer,
            post_body(
                "/api/workspace/yaml/apply",
                "application/json",
                json!({
                    "subject": subject,
                    "text": changed["text"],
                    "reviewDigest": review["digest"]
                })
                .to_string(),
            ),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(applied["changed"], true);

    let stale = browser
        .post("/api/workspace/yaml/view", &json!({"subject": subject}))
        .await;
    let stale = json_reply(stale, StatusCode::BAD_REQUEST);
    assert_eq!(stale["kind"], "invalid-input");
    assert_eq!(
        browser.snapshot().await["documents"][0]["revision"],
        applied["revision"]
    );
    browser.owner.join().unwrap();
}
