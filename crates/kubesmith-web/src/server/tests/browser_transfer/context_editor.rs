use super::*;
use kubesmith_app::commands::{self, BrowserTransferContext, BrowserUploadArgs};
use serde_json::{Value, json};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

const CONFIG: &str = concat!(
    "apiVersion: v1\nkind: Config\n# Original disk bytes\n",
    "clusters:\n- name: server\n  cluster: {server: https://example.invalid}\n",
    "users:\n- name: user\n  user: {token: FICTIONAL_TOKEN}\n",
    "contexts:\n- name: first\n  context: {cluster: server, user: user}\n",
    "- name: second\n  context: {cluster: server, user: user}\n",
    "current-context: first\n",
);

fn post_json(address: SocketAddr, path: &str, body: &str) -> TcpStream {
    let mut stream = TcpStream::connect_timeout(&address, WAIT).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\n\
        Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    stream
}

#[track_caller]
fn json_response(response: &str, status: u16) -> Value {
    let status_line = response.lines().next();
    assert!(
        response.starts_with(&format!("HTTP/1.1 {status} ")),
        "Expected HTTP {status}, got {status_line:?}"
    );
    assert!(response.contains("content-type: application/json"));
    assert!(response.contains("cache-control: no-store"));
    assert!(!response.contains("FICTIONAL_TOKEN"));
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[track_caller]
fn context(address: SocketAddr, operation: &str, args: &Value, status: u16) -> Value {
    let path = format!("/api/workspace/context/{operation}");
    json_response(&reply(post_json(address, &path, &args.to_string())), status)
}

#[track_caller]
fn current_selection(address: SocketAddr, subject: &Value) -> Value {
    context(address, "links", &json!({"subject": subject}), 200)
}

#[test]
fn context_editor_loopback_shares_contexts_without_saving_a_catalog_copy() {
    use kubesmith_app::workspace::LocalInputs;

    let home = std::env::temp_dir().join(format!(
        "kubesmith-context-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&home).unwrap();
    fs::create_dir(home.join(".kube")).unwrap();
    let path = home.join(".kube/alpha");
    fs::write(&path, CONFIG).unwrap();
    let owner = start_owner(
        OwnerStart::BrowserServer {
            settings: crate::test_settings(),
            inputs: LocalInputs {
                home: Some(home.clone()),
                ..LocalInputs::default()
            },
        },
        5,
        || UnixTime(0),
    )
    .unwrap();
    let cache = owner.cache();
    let transfer = BrowserTransferContext::new(owner.submission()).unwrap();
    let sibling = commands::browser_upload(
        &transfer,
        BrowserUploadArgs {
            workspace_id: cache.snapshot().workspace_id().token(),
            display_name: "fictional-beta.yaml".into(),
            acknowledge_shared: true,
        },
        CONFIG.as_bytes().to_vec(),
    )
    .unwrap();
    let Running {
        address,
        shutdown,
        draining_rx,
        server,
    } = run_server(owner);
    let snapshot = || json_response(&reply(send(address, "/api/workspace/snapshot")), 200);
    let catalog = storage_reply(send(address, "/api/workspace/storage"), 200);
    let file = &catalog["files"][0]["id"];
    let catalog_only = json!({"subject":{"id":{"workspaceId":catalog["workspaceId"],
        "sequence": file},"revision":"1"}});
    assert_eq!(
        context(address, "links", &catalog_only, 400)["kind"],
        "invalid-input"
    );
    assert_eq!(snapshot()["documents"].as_array().unwrap().len(), 1);
    let opened = storage_reply(
        post_storage(
            address,
            "open",
            json!({
                "workspaceId":catalog["workspaceId"], "fileId":file, "acknowledgeShared":true
            }),
        ),
        200,
    );
    let before = snapshot();
    let subject = json!({"id":opened,"revision":"1"});
    let peer = json!({"id":sibling,"revision":"1"});
    let graph = current_selection(address, &subject);
    let peer_graph = current_selection(address, &peer);
    assert_eq!(graph["subject"], subject);
    assert_eq!(graph["current"]["name"], "first");
    let first = &graph["contexts"][0]["entry"]["id"];
    let second = &graph["contexts"][1]["entry"]["id"];
    let peer_second = &peer_graph["contexts"][1]["entry"]["id"];
    let server_id = &graph["servers"]["rows"][0]["id"];
    let user_id = &graph["users"]["rows"][0]["id"];
    let wrong = json!({"subject":subject,"entry":peer_second});
    assert_eq!(
        context(address, "detail", &wrong, 400)["kind"],
        "invalid-input"
    );
    let detail = context(
        address,
        "detail",
        &json!({"subject":subject,"entry":second}),
        200,
    );
    assert_eq!(detail["canSetCurrent"], true);
    let pair = json!({"subject":subject,"server":server_id,"user":user_id});
    assert_eq!(context(address, "suggest-name", &pair, 200)["name"], "user");
    let stale = json!({"subject":subject,"target":{"kind":"existing","entry":first},
        "draft":{"namespace":{"kind":"set","value":"example"}}});
    let changed = context(
        address,
        "set-current",
        &json!({"subject":subject,"entry":second}),
        200,
    );
    assert_eq!(changed["kind"], "applied");
    assert_eq!(changed["changed"], true);

    let observed = snapshot();
    let updated = observed["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|document| document["id"] == opened)
        .unwrap();
    assert_eq!(updated["revision"], changed["entry"]["revision"]);
    assert_eq!(
        updated["currentContext"],
        json!({"kind":"set","name":"second"})
    );
    let changes_path = format!(
        "/api/workspace/changes?workspaceId={}&cursor={}",
        before["workspaceId"].as_str().unwrap(),
        before["cursor"].as_str().unwrap()
    );
    let changes = json_response(&reply(send(address, &changes_path)), 200);
    assert_eq!(changes["cursor"], observed["cursor"]);
    assert_eq!(changes["batches"].as_array().unwrap().len(), 1);
    let latest = json!({"id":opened, "revision":changed["entry"]["revision"]});
    let new_graph = current_selection(address, &latest);
    assert_eq!(new_graph["current"]["name"], "second");
    assert_eq!(
        current_selection(address, &peer)["current"]["name"],
        "first"
    );
    assert_eq!(
        context(address, "apply", &stale, 400)["kind"],
        "invalid-input"
    );
    assert_eq!(snapshot(), observed);

    let edit = json!({"subject":latest,"target":{"kind":"existing","entry":changed["entry"]},
        "draft":{"namespace":{"kind":"set","value":"example"}}});
    let roomy = format!("{edit}{}", " ".repeat(8192));
    let result = json_response(
        &reply(post_json(address, "/api/workspace/context/apply", &roomy)),
        200,
    );
    assert_eq!(result["changed"], true);
    let applied = json!({"id":opened, "revision":result["entry"]["revision"]});
    assert_eq!(
        current_selection(address, &applied)["contexts"][1]["namespace"],
        "example"
    );
    let undo = context(address, "undo", &json!({"subject":applied}), 200);
    assert_eq!(undo["canRedo"], true);
    assert!(current_selection(address, &undo["subject"])["contexts"][1]["namespace"].is_null());
    let redo = context(address, "redo", &json!({"subject":undo["subject"]}), 200);
    assert_eq!(redo["canRedo"], false);
    let download = json!({
        "documentId":opened,"revision":redo["subject"]["revision"],"mode":"full","filename":"alpha.yaml"
    });
    let attachment = reply(post_json(
        address,
        "/api/workspace/download",
        &download.to_string(),
    ));
    assert!(attachment.starts_with("HTTP/1.1 200 "));
    assert!(attachment.contains("content-disposition: attachment;"));
    assert!(attachment.contains("cache-control: no-store"));
    let bytes = attachment.split_once("\r\n\r\n").unwrap().1;
    assert!(bytes.contains("current-context: second"));
    assert!(bytes.contains("namespace: example"));
    assert!(bytes.contains("FICTIONAL_TOKEN"));
    assert_eq!(fs::read(&path).unwrap(), CONFIG.as_bytes());
    shutdown.send(()).unwrap();
    draining_rx.recv_timeout(WAIT).unwrap();
    server.join().unwrap().unwrap();
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn context_editor_bounds_input_and_keeps_both_cached_reads_live_during_apply() {
    static APPLY_GATE: OnceLock<Gate> = OnceLock::new();
    static PAUSE: AtomicBool = AtomicBool::new(false);
    fn clock() -> UnixTime {
        if PAUSE.swap(false, Ordering::SeqCst) {
            let gate = APPLY_GATE.get().unwrap();
            gate.started.send(()).unwrap();
            gate.release.lock().unwrap().recv_timeout(WAIT).unwrap();
        }
        UnixTime(0)
    }

    let owner = start_owner(
        OwnerStart::Browser {
            settings: crate::test_settings(),
        },
        5,
        clock,
    )
    .unwrap();
    let cache = owner.cache();
    let transfer = BrowserTransferContext::new(owner.submission()).unwrap();
    let id = commands::browser_upload(
        &transfer,
        BrowserUploadArgs {
            workspace_id: cache.snapshot().workspace_id().token(),
            display_name: "fictional-config.yaml".into(),
            acknowledge_shared: true,
        },
        CONFIG.as_bytes().to_vec(),
    )
    .unwrap();
    let Running {
        address,
        shutdown,
        draining_rx,
        server,
    } = run_server(owner);
    for (operation, limit) in [("links", 8192), ("apply", 8 * 1024 * 1024)] {
        let mut stream = TcpStream::connect_timeout(&address, WAIT).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        write!(
            stream,
            "POST /api/workspace/context/{operation} HTTP/1.1\r\nHost: {address}\r\n\
            Content-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        chunk(&mut stream, &" ".repeat(limit));
        chunk(&mut stream, " ");
        assert_eq!(json_response(&reply(stream), 413)["kind"], "invalid-input");
    }

    let snapshot = || json_response(&reply(send(address, "/api/workspace/snapshot")), 200);
    let initial = snapshot();
    let subject = json!({"id":id,"revision":initial["documents"][0]["revision"]});
    let graph = current_selection(address, &subject);
    let edit = json!({"subject":subject,"target":{"kind":"existing",
        "entry":graph["contexts"][0]["entry"]["id"]},"draft":{"name":"changed"}});
    let (started, waiting) = mpsc::channel();
    let (release, pause) = mpsc::channel();
    assert!(
        APPLY_GATE
            .set(Gate {
                started,
                release: Mutex::new(pause)
            })
            .is_ok()
    );
    PAUSE.store(true, Ordering::SeqCst);
    let pending = post_json(address, "/api/workspace/context/apply", &edit.to_string());
    waiting.recv_timeout(WAIT).unwrap();
    let occupied: Vec<_> = (1..crate::transfer::ACTIVE_LIMIT)
        .map(|_| upload(address).unwrap())
        .collect();
    let busy = reply(post_json(address, "/api/workspace/context/links", "{}"));
    assert_eq!(json_response(&busy, 503)["kind"], "internal");
    assert_eq!(snapshot(), initial);
    let changes_path = format!(
        "/api/workspace/changes?workspaceId={}&cursor={}",
        initial["workspaceId"].as_str().unwrap(),
        initial["cursor"].as_str().unwrap()
    );
    let changes = json_response(&reply(send(address, &changes_path)), 200);
    assert_eq!(changes["cursor"], initial["cursor"]);
    assert_eq!(changes["batches"], json!([]));
    drop(occupied);
    shutdown.send(()).unwrap();
    draining_rx.recv_timeout(WAIT).unwrap();
    assert!(!server.is_finished());
    release.send(()).unwrap();
    assert_eq!(json_response(&reply(pending), 200)["changed"], true);
    server.join().unwrap().unwrap();
    assert_eq!(
        cache.snapshot().startup,
        StartupState::Incomplete(StartupFailure::Stopped)
    );
}
