use super::*;

const LINKS: &str = "/api/workspace/context/links";
const APPLY: &str = "/api/workspace/context/apply";

#[tokio::test]
async fn context_editor_keeps_transfer_gates_and_requires_named_input() {
    let browser = Browser::new().await;
    let upload = browser.upload("kind: Config\n").await;
    let initial = browser.snapshot().await;
    for path in [
        "/api/workspace/context/detail",
        LINKS,
        APPLY,
        "/api/workspace/context/set-current",
        "/api/workspace/context/undo",
        "/api/workspace/context/redo",
        "/api/workspace/context/suggest-name",
    ] {
        for headers in [
            [(HOST, "foreign.invalid"), (ORIGIN, "http://localhost")],
            [(HOST, "localhost"), (ORIGIN, "https://foreign.invalid")],
        ] {
            let reply = send_request(
                browser.router.clone(),
                request_with(Method::POST, path, &headers),
            )
            .await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN);
            assert!(reply.header(CACHE_CONTROL).is_none());
            assert!(cors_headers(&reply).is_empty());
        }
        let reply = send_request(browser.router.clone(), request(Method::GET, path)).await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    }

    let subject = json!({"id": upload["documentId"], "revision": upload["revision"]});
    let valid = json!({"subject": subject});
    let mut path = valid.clone();
    path["path"] = json!("FICTIONAL_TOKEN");
    let mut numeric_revision = valid.clone();
    numeric_revision["subject"]["revision"] = json!(1);
    for body in [
        format!(r#"{{"subject":{subject},"subject":{subject}}}"#),
        json!([subject]).to_string(),
        path.to_string(),
        numeric_revision.to_string(),
    ] {
        browser
            .invalid(
                post_body(LINKS, "application/json", body),
                StatusCode::BAD_REQUEST,
            )
            .await;
    }
    let duplicate = format!(
        r#"{{"subject":{subject},"target":{{"kind":"new"}},"draft":{{"name":"first","name":"FICTIONAL_TOKEN"}}}}"#
    );
    browser
        .invalid(
            post_body(APPLY, "application/json", duplicate),
            StatusCode::BAD_REQUEST,
        )
        .await;

    json_reply(
        browser
            .post(
                REMOVE,
                &json!({
                    "documentId": upload["documentId"], "revision": upload["revision"],
                    "confirmForEveryone": true
                }),
            )
            .await,
        StatusCode::OK,
    );
    json_reply(browser.post(LINKS, &valid).await, StatusCode::BAD_REQUEST);
    let latest = browser.snapshot().await;
    assert_eq!(initial["documents"].as_array().unwrap().len(), 1);
    assert_eq!(latest["documents"], json!([]));
    browser.owner.join().unwrap();
}
