use super::*;
use kubesmith_app::commands::{self, BrowserTransferContext, BrowserUploadArgs};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

const CLAIM: &str = "fictional-user-claim";
const JWT: &str = concat!(
    "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.",
    "eyJzdWIiOiJmaWN0aW9uYWwtdXNlci1jbGFpbSIsImV4cCI6MTgwMDAwMDAwMH0.",
    "ZmljdGlvbmFsLXNpZ25hdHVyZQ"
);

fn post(address: SocketAddr, operation: &str) -> TcpStream {
    let mut stream = TcpStream::connect_timeout(&address, WAIT).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "POST /api/workspace/user/{operation} HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\n\
        Content-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    stream
}

fn body(response: &str, status: u16) -> Value {
    assert!(response.starts_with(&format!("HTTP/1.1 {status} ")));
    assert!(response.contains("cache-control: no-store"));
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[test]
fn user_editor_loopback_shares_limits_and_leaves_cache_reads_live_during_inspection() {
    static INSPECT_GATE: OnceLock<Gate> = OnceLock::new();
    static PAUSE: AtomicBool = AtomicBool::new(false);
    fn clock() -> UnixTime {
        if PAUSE.swap(false, Ordering::SeqCst) {
            let gate = INSPECT_GATE.get().unwrap();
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
            display_name: "fictional-config.yaml".into(),
            acknowledge_shared: true,
        },
        format!("kind: Config\nusers:\n- name: first\n  user: {{token: {JWT}}}\n").into_bytes(),
    )
    .unwrap();
    let Running {
        address,
        shutdown,
        draining_rx,
        server,
    } = run_server(owner);

    for (route, limit) in [("inspect", 8192), ("apply", 8 * 1024 * 1024)] {
        let mut excessive = post(address, route);
        chunk(&mut excessive, &" ".repeat(limit));
        chunk(&mut excessive, " ");
        assert_eq!(body(&reply(excessive), 413)["kind"], "invalid-input");
    }
    let snapshot = || body(&reply(send(address, "/api/workspace/snapshot")), 200);
    let initial = snapshot();
    let entry = &initial["documents"][0]["entries"]["users"]["rows"][0]["id"];
    let mut args = json!({"subject":{"id":id,"revision":entry["revision"]},"entry":entry,
        "inspection":{"kind":"jwt-payload","field":{"kind":"token"}}});
    let mut malformed = post(address, "inspect");
    args["path"] = json!(CLAIM);
    chunk(&mut malformed, &args.to_string());
    chunk(&mut malformed, "");
    let response = reply(malformed);
    assert_eq!(body(&response, 400)["kind"], "invalid-input");
    assert!(!response.contains(CLAIM));
    args.as_object_mut().unwrap().remove("path");

    let (started, waiting) = mpsc::channel();
    let (release, pause) = mpsc::channel();
    assert!(
        INSPECT_GATE
            .set(Gate {
                started,
                release: Mutex::new(pause)
            })
            .is_ok()
    );
    PAUSE.store(true, Ordering::SeqCst);
    let mut inspect = post(address, "inspect");
    chunk(&mut inspect, &args.to_string());
    chunk(&mut inspect, "");
    waiting.recv_timeout(WAIT).unwrap();
    let occupied: Vec<_> = (1..crate::transfer::ACTIVE_LIMIT)
        .map(|_| upload(address).unwrap())
        .collect();
    let busy = reply(post(address, "reveal"));
    assert!(busy.starts_with("HTTP/1.1 503 "));
    assert!(busy.contains("cache-control: no-store"));
    drop(occupied);
    assert_eq!(snapshot(), initial);
    shutdown.send(()).unwrap();
    draining_rx.recv_timeout(WAIT).unwrap();
    assert!(!server.is_finished());
    release.send(()).unwrap();
    let disclosed = reply(inspect);
    assert_eq!(
        body(&disclosed, 200)["payload"]["claims"][0]["value"],
        CLAIM
    );
    assert!(!disclosed.contains(JWT));
    assert!(!disclosed.contains("ZmljdGlvbmFsLXNpZ25hdHVyZQ"));
    server.join().unwrap().unwrap();
    assert_eq!(
        cache.snapshot().startup,
        StartupState::Incomplete(StartupFailure::Stopped)
    );
}
