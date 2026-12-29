use super::*;

use serde_json::{Value, json};
use std::io::Write;
use std::net::TcpStream;

const CONFIG: &str =
    "apiVersion: v1\nkind: Config\nusers:\n- name: visitor\n  user: {token: FICTIONAL_TOKEN}\n";

fn json_body(response: String, status: u16) -> Value {
    assert!(response.starts_with(&format!("HTTP/1.1 {status} ")));
    assert!(response.contains("cache-control: no-store"));
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

fn post_yaml(address: SocketAddr, route: &str, args: &Value, status: u16) -> Value {
    let body = args.to_string();
    let mut stream = TcpStream::connect_timeout(&address, WAIT).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "POST /api/workspace/yaml/{route} HTTP/1.1\r\nHost: {address}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    json_body(reply(stream), status)
}

#[test]
fn loopback_yaml_edits_publish_to_two_clients_and_refuse_stale_reads() {
    let owner = start_owner(
        OwnerStart::Browser {
            settings: crate::test_settings(),
        },
        10,
        || UnixTime(0),
    )
    .unwrap();
    let cache = owner.cache();
    let Running {
        address,
        shutdown,
        draining_rx,
        server,
    } = run_server(owner);
    let workspace_id = cache.snapshot().workspace_id().token();
    let metadata = json!({
        "workspaceId": workspace_id,
        "displayName": "loopback.yaml",
        "acknowledgeShared": true
    });
    let multipart = format!(
        "--example\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\r\n{metadata}\r\n\
         --example\r\nContent-Disposition: form-data; name=\"file\"; filename=\"upload.bin\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n{CONFIG}\r\n--example--\r\n"
    );
    let mut stream = upload(address).unwrap();
    chunk(&mut stream, &multipart);
    chunk(&mut stream, "");
    let uploaded = json_body(reply(stream), 200);
    let snapshot = json_body(reply(send(address, "/api/workspace/snapshot")), 200);
    let document = &snapshot["documents"][0];
    assert_eq!(document["id"], uploaded);
    let subject = json!({"id": uploaded, "revision": document["revision"]});

    let view = post_yaml(address, "view", &json!({"subject": subject}), 200);
    assert!(!view["text"].as_str().unwrap().contains("FICTIONAL_TOKEN"));
    let changed = json!({
        "subject": subject,
        "text": "apiVersion: v1\nkind: Config\ncurrent-context: dangling\n",
        "reviewDigest": null
    });
    let review = post_yaml(address, "review", &changed, 200);
    assert!(review["errorCount"].as_u64().unwrap() > 0);
    post_yaml(
        address,
        "apply",
        &json!({"subject":subject,"text":changed["text"],"reviewDigest":null}),
        400,
    );
    let applied = post_yaml(
        address,
        "apply",
        &json!({
            "subject": subject,
            "text": changed["text"],
            "reviewDigest": review["digest"]
        }),
        200,
    );
    assert_eq!(applied["changed"], true);
    let stale = post_yaml(address, "view", &json!({"subject": subject}), 400);
    assert_eq!(stale["kind"], "invalid-input");
    assert_eq!(
        json_body(reply(send(address, "/api/workspace/snapshot")), 200)["documents"][0]["revision"],
        applied["revision"]
    );

    shutdown.send(()).unwrap();
    draining_rx.recv_timeout(WAIT).unwrap();
    server.join().unwrap().unwrap();
}
