use super::*;
use crate::router;

mod context_editor;
mod user_editor;
mod yaml_editor;
use std::sync::OnceLock;
use std::time::Instant;

struct Gate {
    started: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

static GATE: OnceLock<Gate> = OnceLock::new();

fn stalled_clock() -> UnixTime {
    let gate = GATE.get().unwrap();
    gate.started.send(()).unwrap();
    gate.release.lock().unwrap().recv_timeout(WAIT).unwrap();
    UnixTime(0)
}

fn upload(address: SocketAddr) -> Option<TcpStream> {
    let mut stream = TcpStream::connect_timeout(&address, WAIT).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "POST /api/workspace/upload HTTP/1.1\r\nHost: {address}\r\n\
        Content-Type: multipart/form-data; boundary=example\r\n\
        Transfer-Encoding: chunked\r\nConnection: close\r\nExpect: 100-continue\r\n\r\n"
    )
    .unwrap();
    let mut line = [0; 25];
    stream.read_exact(&mut line).unwrap();
    if line.starts_with(b"HTTP/1.1 503 ") {
        return None;
    }
    assert_eq!(&line, b"HTTP/1.1 100 Continue\r\n\r\n");
    Some(stream)
}

fn reply(mut stream: TcpStream) -> String {
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn check_disconnections(address: SocketAddr) -> TcpStream {
    let pending: Vec<_> = (0..crate::transfer::ACTIVE_LIMIT)
        .map(|_| upload(address).unwrap())
        .collect();
    assert!(upload(address).is_none());
    drop(pending);
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(stream) = upload(address) {
            return stream;
        }
        assert!(Instant::now() < deadline);
    }
}

fn chunk(stream: &mut TcpStream, data: &str) {
    write!(stream, "{:x}\r\n{data}\r\n", data.len()).unwrap();
}

#[test]
fn chunked_upload_keeps_reads_live_and_shutdown_waits_for_publication() {
    let (started, waiting) = mpsc::channel();
    let (release, pause) = mpsc::channel();
    assert!(
        GATE.set(Gate {
            started,
            release: Mutex::new(pause)
        })
        .is_ok()
    );
    let owner = start_owner(
        OwnerStart::Browser {
            settings: crate::test_settings(),
        },
        5,
        stalled_clock,
    )
    .unwrap();
    let cache = owner.cache();
    let Running {
        address,
        shutdown,
        draining_rx,
        server,
    } = run_server(owner);
    let mut large = check_disconnections(address);
    chunk(
        &mut large,
        "--example\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\r\n",
    );
    // Stop one byte into the excess. Wait for rejection before the chunk ends.
    write!(large, "{:x}\r\n{}", 8194, "x".repeat(8193)).unwrap();
    assert!(reply(large).starts_with("HTTP/1.1 413 "));

    let id = cache.snapshot().workspace_id().token();
    let metadata =
        serde_json::json!({"workspaceId":id, "displayName":"config", "acknowledgeShared":true});
    let body = format!(
        "--example\r\nContent-Disposition: form-data; name=\"file\"; filename=\"upload.bin\"\r\n\r\nkind: Config\n\r\n\
        --example\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\r\n{metadata}\r\n--example--"
    );
    let mut trailing = upload(address).unwrap();
    chunk(&mut trailing, &body);
    chunk(&mut trailing, "junk");
    chunk(&mut trailing, "");
    assert!(reply(trailing).starts_with("HTTP/1.1 400 "));

    let mut valid = upload(address).unwrap();
    for part in body.as_bytes().chunks(3) {
        chunk(&mut valid, std::str::from_utf8(part).unwrap());
    }
    chunk(&mut valid, "");
    waiting.recv_timeout(WAIT).unwrap();
    let snapshot = reply(send(address, "/api/workspace/snapshot"));
    assert!(snapshot.starts_with("HTTP/1.1 200 "));
    assert!(snapshot.contains("\"documents\":[]"));
    shutdown.send(()).unwrap();
    draining_rx.recv_timeout(WAIT).unwrap();
    assert_eq!(cache.snapshot().startup, StartupState::BrowserEmpty);
    release.send(()).unwrap();
    let response = reply(valid);
    assert!(response.starts_with("HTTP/1.1 200 "));
    assert!(response.contains(&id));
    server.join().unwrap().unwrap();
    assert_eq!(
        cache.snapshot().startup,
        StartupState::Incomplete(StartupFailure::Stopped)
    );
}

#[test]
fn server_storage_lost_save_reply_keeps_cache_live_and_shutdown_waits_for_the_write() {
    use kubesmith_app::commands::{self, BrowserTransferContext, BrowserUploadArgs};
    use kubesmith_app::workspace::LocalInputs;
    use serde_json::json;
    use std::fs;
    use std::sync::atomic::{AtomicBool, Ordering};
    static PAUSE: AtomicBool = AtomicBool::new(false);
    static SAVE_GATE: OnceLock<Gate> = OnceLock::new();
    fn clock() -> UnixTime {
        if PAUSE.swap(false, Ordering::SeqCst) {
            let gate = SAVE_GATE.get().unwrap();
            gate.started.send(()).unwrap();
            gate.release.lock().unwrap().recv_timeout(WAIT).unwrap();
        }
        UnixTime(1_790_000_000)
    }
    let (started, waiting) = mpsc::channel();
    let (release, pause) = mpsc::channel();
    assert!(
        SAVE_GATE
            .set(Gate {
                started,
                release: Mutex::new(pause)
            })
            .is_ok()
    );
    let home = std::env::temp_dir().join(format!(
        "kubesmith-save-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&home).unwrap();
    fs::create_dir(home.join(".kube")).unwrap();
    let owner = start_owner(
        OwnerStart::BrowserServer {
            settings: crate::test_settings(),
            inputs: LocalInputs {
                home: Some(home.clone()),
                ..LocalInputs::default()
            },
        },
        5,
        clock,
    )
    .unwrap();
    let cache = owner.cache();
    let context = BrowserTransferContext::new(owner.submission()).unwrap();
    let catalog = commands::browser_storage(&context).unwrap();
    let original = "kind: Config\r\n# FICTIONAL_TOKEN\r\n";
    let document = commands::browser_upload(
        &context,
        BrowserUploadArgs {
            workspace_id: catalog.workspace_id,
            display_name: "file".into(),
            acknowledge_shared: true,
        },
        original.as_bytes().to_vec(),
    )
    .unwrap();
    fs::write(home.join(".kube/existing"), original).unwrap();
    let Running {
        address,
        shutdown,
        draining_rx,
        server,
    } = run_server(owner);
    let list = storage_reply(send(address, "/api/workspace/storage"), 200);
    let opened = storage_reply(
        post_storage(
            address,
            "open",
            json!({
                "workspaceId":list["workspaceId"],"fileId":list["files"][0]["id"],"acknowledgeShared":true
            }),
        ),
        200,
    );
    assert_ne!(opened, json!(document));
    let mut args = json!({
        "documentId":document,"revision":"1","folderId":list["folders"][0]["id"],"name":"../FICTIONAL_TOKEN"
    });
    storage_reply(post_storage(address, "review", args.clone()), 400);
    args["name"] = json!("saved");
    let review = storage_reply(post_storage(address, "review", args), 200);
    assert!(review["suggestion"].is_null());
    assert_eq!(review["errorCount"], 0);
    storage_reply(
        post_storage(
            address,
            "save",
            json!({
                "documentId":document,"revision":"1","reviewId":review["reviewId"],"replace":false
            }),
        ),
        400,
    );
    PAUSE.store(true, Ordering::SeqCst);
    let stream = post_storage(
        address,
        "save",
        json!({
            "documentId":document,"revision":"1","reviewId":review["reviewId"],
            "replace":false,"acknowledgedErrors":null
        }),
    );
    waiting.recv_timeout(WAIT).unwrap();
    drop(stream);
    let snapshot = reply(send(address, "/api/workspace/snapshot"));
    assert!(snapshot.starts_with("HTTP/1.1 200 "));
    assert!(!snapshot.contains("FICTIONAL_TOKEN"));
    assert!(!home.join(".kube/saved").exists());
    shutdown.send(()).unwrap();
    draining_rx.recv_timeout(WAIT).unwrap();
    assert!(!server.is_finished());
    release.send(()).unwrap();
    server.join().unwrap().unwrap();
    assert_eq!(
        cache.snapshot().startup,
        StartupState::Incomplete(StartupFailure::Stopped)
    );
    assert!(fs::read(home.join(".kube/saved")).unwrap() == original.as_bytes());
    fs::remove_dir_all(home).unwrap();
}

struct Running {
    address: SocketAddr,
    shutdown: tokio::sync::oneshot::Sender<()>,
    draining_rx: mpsc::Receiver<()>,
    server: std::thread::JoinHandle<Result<(), ServeError>>,
}

fn run_server(owner: WorkspaceOwner) -> Running {
    let desired = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let bound = bind(Listen::Exact(desired), desired).unwrap();
    let address = bound.listener.local_addr().unwrap();
    let (shutdown, shutdown_rx) = tokio::sync::oneshot::channel();
    let (draining, draining_rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        serve_owned(owner, |workspace| {
            let start = Start {
                bound,
                frontend_embedded: false,
                routes: router(&[], workspace),
                announce_stdout: true,
            };
            let stop = async move {
                shutdown_rx.await.unwrap();
                draining.send(()).unwrap();
            };
            runtime()
                .unwrap()
                .block_on(run(start, stop, &mut Vec::new(), &mut Vec::new()))
                .map_err(ServeError::Run)
        })
    });
    Running {
        address,
        shutdown,
        draining_rx,
        server,
    }
}

fn post_storage(address: SocketAddr, operation: &str, value: serde_json::Value) -> TcpStream {
    let mut stream = TcpStream::connect_timeout(&address, WAIT).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let body = value.to_string();
    write!(
        stream,
        "POST /api/workspace/storage/{operation} HTTP/1.1\r\nHost: {address}\r\n\
        Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    stream
}

fn storage_reply(stream: TcpStream, status: u16) -> serde_json::Value {
    let response = reply(stream);
    assert!(response.starts_with(&format!("HTTP/1.1 {status} ")));
    assert!(response.contains("cache-control: no-store"));
    assert!(!response.contains("FICTIONAL_TOKEN"));
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[test]
fn cluster_editor_chunked_limits_shared_slots_and_shutdown_during_apply() {
    use kubesmith_app::commands::{self, BrowserTransferContext, BrowserUploadArgs};
    use serde_json::json;
    static APPLY_GATE: OnceLock<Gate> = OnceLock::new();
    fn clock() -> UnixTime {
        if let Some(gate) = APPLY_GATE.get() {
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
    let context = BrowserTransferContext::new(owner.submission()).unwrap();
    let id = commands::browser_upload(
        &context,
        BrowserUploadArgs {
            workspace_id: cache.snapshot().workspace_id().token(),
            display_name: "config".into(),
            acknowledge_shared: true,
        },
        b"kind: Config\n".to_vec(),
    )
    .unwrap();
    let Running {
        address,
        shutdown,
        draining_rx,
        server,
    } = run_server(owner);
    let post = |operation: &str| {
        let mut stream = TcpStream::connect_timeout(&address, WAIT).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        write!(stream,"POST /api/workspace/cluster/{operation} HTTP/1.1\r\nHost: {address}\r\n\
            Content-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").unwrap();
        stream
    };
    for (route, limit) in [("detail", 8192), ("apply", 8 * 1024 * 1024)] {
        let mut large = post(route);
        chunk(&mut large, &" ".repeat(limit));
        chunk(&mut large, " ");
        assert!(reply(large).starts_with("HTTP/1.1 413 "));
    }
    let mut apply = post("apply");
    let args = json!({"subject":{"id":id,"revision":"1"},"target":{"kind":"new"},
        "draft":{"name":{"kind":"set","value":"created"},"server":{"kind":"set","value":"https://example.invalid"}}});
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
    chunk(&mut apply, &args.to_string());
    chunk(&mut apply, "");
    waiting.recv_timeout(WAIT).unwrap();
    let uploads: Vec<_> = (1..crate::transfer::ACTIVE_LIMIT)
        .map(|_| upload(address).unwrap())
        .collect();
    assert!(reply(post("undo")).starts_with("HTTP/1.1 503 "));
    drop(uploads);
    let snapshot = reply(send(address, "/api/workspace/snapshot"));
    assert!(snapshot.starts_with("HTTP/1.1 200 "));
    assert!(!snapshot.contains("created"));
    shutdown.send(()).unwrap();
    draining_rx.recv_timeout(WAIT).unwrap();
    assert!(!server.is_finished());
    release.send(()).unwrap();
    let applied = storage_reply(apply, 200);
    assert_eq!(applied["entry"]["revision"], "2");
    server.join().unwrap().unwrap();
    assert_eq!(
        cache.snapshot().startup,
        StartupState::Incomplete(StartupFailure::Stopped)
    );
}
