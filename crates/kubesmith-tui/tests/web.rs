//! Tests that start the real `kubesmith --web` and talk to it over TCP.
//!
//! Each run gets the temporary home and XDG folders of [`isolate`], so no
//! test reads the real settings.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};
use std::{fmt, fs};

/// The longest time a test waits for the binary.
const TIMEOUT: Duration = Duration::from_secs(20);

/// A running `kubesmith --web`. The drop kills the process if it still runs.
struct Server {
    child: Child,
    address: SocketAddr,
    // The open pipes keep later writes of the server to stdout and stderr from failing.
    _stdout: BufReader<ChildStdout>,
    stderr: ChildStderr,
}

impl Server {
    /// Kill the server and return all that it wrote to stderr.
    fn stop_and_read_stderr(&mut self) -> String {
        self.stop();
        let mut text = String::new();
        self.stderr
            .read_to_string(&mut text)
            .expect("stderr is UTF-8");
        text
    }

    fn stop(&mut self) {
        // The process can be gone already. Then `kill` fails, and the test does not care.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The end of a start that printed no address: the exit status and stderr.
struct StartFailure {
    status: ExitStatus,
    stderr: String,
}

impl fmt::Display for StartFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}, stderr: {:?}", self.status, self.stderr)
    }
}

/// The temporary folder of the home and the XDG folders of all runs. It is
/// removed when the test process ends.
fn isolated_root() -> &'static Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    ROOT.get_or_init(|| tempfile::tempdir().expect("temporary folder"))
        .path()
}

/// Give `command` a temporary home and XDG folders, and remove the settings
/// path of the environment.
fn isolate(command: &mut Command) -> &mut Command {
    let root = isolated_root();
    let config = root.join("config/kubesmith/config.toml");
    if !config.exists() {
        fs::create_dir_all(config.parent().expect("settings parent")).expect("settings folder");
        fs::write(&config, "").expect("isolated settings");
    }
    command
        .env("HOME", root.join("home"))
        .env("USERPROFILE", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_CONFIG_DIRS", root.join("config-dirs"))
        .env("KUBESMITH_SYSTEM_CONFIG_DIR", root.join("system-config"))
        .env("APPDATA", root.join("appdata"))
        .env("PROGRAMDATA", root.join("programdata"))
        .env("KUBESMITH_CONFIG", config)
        .env_remove("KUBECONFIG")
}

/// Make the command that runs `kubesmith` with `args`.
fn kubesmith_command(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kubesmith"));
    isolate(&mut command).args(args);
    command
}

/// Run `command` and read the address from the line `listening on http://...`.
/// When the process prints another line or nothing, wait for its exit and return the failure.
fn spawn(mut command: Command) -> Result<Server, StartFailure> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let mut line = String::new();
    stdout.read_line(&mut line).expect("stdout is readable");
    let Some(address) = line.trim_end().strip_prefix("listening on http://") else {
        let status = wait_for_exit(&mut child);
        let mut text = String::new();
        stderr.read_to_string(&mut text).expect("stderr is UTF-8");
        return Err(StartFailure {
            status,
            stderr: text,
        });
    };
    Ok(Server {
        address: address.parse().expect("the line holds a socket address"),
        child,
        _stdout: stdout,
        stderr,
    })
}

/// Start `kubesmith` with `args`. Fail the test with the exit status and stderr when it does not start.
fn start(args: &[&str]) -> Server {
    spawn(kubesmith_command(args))
        .unwrap_or_else(|failure| panic!("the server did not start: {failure}"))
}

/// Return a port that is free now. Another process can take it before the caller uses it.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port()
}

/// Send `GET path` over a plain TCP connection and return the full response text.
fn http_get(address: SocketAddr, path: &str) -> String {
    http_get_with_host(address, path, &address.to_string())
}

/// Send `GET path` with the header `Host: host` and return the full response text.
fn http_get_with_host(address: SocketAddr, path: &str, host: &str) -> String {
    http_request(address, "GET", path, host)
}

fn http_request(address: SocketAddr, method: &str, path: &str, host: &str) -> String {
    let mut stream = TcpStream::connect(address).expect("the server accepts");
    stream
        .set_read_timeout(Some(TIMEOUT))
        .expect("the timeout is valid");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .expect("the request is sent");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("the response is readable");
    response
}

/// Send a JSON POST over a plain TCP connection and return the full response text.
fn http_post_json(address: SocketAddr, path: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(address).expect("the server accepts");
    stream
        .set_read_timeout(Some(TIMEOUT))
        .expect("the timeout is valid");
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nMCP-Protocol-Version: 2025-11-25\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("the request is sent");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("the response is readable");
    response
}

/// Wait until `child` exits. Kill it and fail the test after [`TIMEOUT`].
fn wait_for_exit(child: &mut Child) -> ExitStatus {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().expect("the status is readable") {
            return status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("the binary did not exit in {TIMEOUT:?}");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Run `kubesmith` with `args` until it exits and return the status and stderr.
fn run_to_exit(args: &[&str]) -> (ExitStatus, String) {
    let mut child = kubesmith_command(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    let status = wait_for_exit(&mut child);
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .expect("stderr is piped")
        .read_to_string(&mut stderr)
        .expect("stderr is UTF-8");
    (status, stderr)
}

/// Send the signal `name` (for example `TERM`) to the server with the `kill` command.
#[cfg(unix)]
fn send_signal(server: &Server, name: &str) {
    let status = Command::new("kill")
        .arg(format!("-{name}"))
        .arg(server.child.id().to_string())
        .status()
        .expect("kill starts");
    assert!(status.success(), "kill -{name} failed");
}

#[test]
fn listen_on_port_0_prints_the_real_address_and_answers_the_api() {
    let server = start(&["--web", "--listen", "127.0.0.1:0"]);
    assert_eq!(server.address.ip().to_string(), "127.0.0.1");
    assert_ne!(server.address.port(), 0);

    let response = http_get(server.address, "/api/app-info");
    assert!(
        response.starts_with("HTTP/1.1 200 OK\r\n"),
        "response: {response}"
    );
    assert!(response.contains("content-type: application/json\r\n"));
    let expected = format!(
        "{{\"name\":\"kubesmith\",\"version\":\"{}\"}}",
        kubesmith_core::VERSION
    );
    assert!(response.ends_with(&expected), "response: {response}");
}

#[test]
fn mcp_streamable_http_initializes_on_its_dedicated_listener() {
    let server = start(&["--mcp-listen", "127.0.0.1:0"]);
    let response = http_post_json(
        server.address,
        "/mcp",
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
    );
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert!(response.contains("\"name\":\"kubesmith\""), "{response}");
}

#[test]
fn missing_settings_file_does_not_stop_the_web_mode() {
    let missing = isolated_root().join("nowhere/kubesmith.toml");
    let missing = missing.to_str().expect("UTF-8 path");
    let mut server = start(&["--web", "--listen", "127.0.0.1:0", "--config", missing]);
    assert!(http_get(server.address, "/healthz").ends_with("\r\n\r\nok"));
    let stderr = server.stop_and_read_stderr();
    assert!(!stderr.contains("warning"), "stderr: {stderr}");
}

#[test]
fn real_web_clients_share_an_empty_workspace_with_populated_host_inputs() {
    let root = tempfile::tempdir().unwrap();
    let fake_config = "apiVersion: v1\nkind: Config\nusers: [{name: fictional-private-name, user: {token: fictional-private-token}}]\n";
    for file in [
        "home/.kube/config",
        "home/settings/private-config",
        "env/private-env-config",
        "cli/private-dir/config",
        "cli/private-positional.yaml",
        "mnt/private-mount/config",
    ] {
        let file = root.path().join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, fake_config).unwrap();
    }
    let settings = root.path().join("settings.toml");
    fs::write(
        &settings,
        "[sources]\nfiles = ['~/settings/private-config']\n[appearance]\nmode = 'dark'\n",
    )
    .unwrap();
    let mut command = kubesmith_command(&["--web", "--listen", "127.0.0.1:0", "--config"]);
    isolate(&mut command);
    command
        .arg(settings)
        .arg("--dir")
        .arg(root.path().join("cli/private-dir"))
        .arg(root.path().join("cli/private-positional.yaml"))
        .arg(root.path().join("mnt/private-mount"))
        .env("HOME", root.path().join("home"))
        .env("USERPROFILE", root.path().join("home"))
        .env("KUBECONFIG", root.path().join("env/private-env-config"));
    let fixture =
        spawn(command).unwrap_or_else(|failure| panic!("the server did not start: {failure}"));
    let address = fixture.address;
    let snapshot_path = "/api/workspace/snapshot";
    let deadline = Instant::now() + TIMEOUT;
    let snapshot = loop {
        let response = http_get(address, snapshot_path);
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(headers.contains("content-type: application/json"));
        assert!(headers.contains("cache-control: no-store"));
        assert!(body.contains("\"mode\":\"browser\""));
        if body.contains("\"kind\":\"browser-empty\"") {
            break body.to_owned();
        }
        assert!(body.contains("\"kind\":\"initializing\""), "{body}");
        assert!(
            Instant::now() < deadline,
            "browser startup did not complete"
        );
        thread::sleep(Duration::from_millis(10));
    };
    for metadata in [
        "\"monitor\":{\"kind\":\"off\"}",
        "\"sources\":[]",
        "\"documents\":[]",
        "\"rows\":[]",
        "\"openDocumentCount\":0",
        "\"remaining\":0",
        "\"theme\":{\"value\":\"dark\",\"origin\":\"user-file\"",
    ] {
        assert!(
            snapshot.contains(metadata),
            "metadata {metadata}: {snapshot}"
        );
    }
    for marker in [
        "private-config",
        "private-env-config",
        "private-dir",
        "private-positional",
        "private-mount",
        "fictional-private-name",
        "fictional-private-token",
        "settings.toml",
    ] {
        assert!(!snapshot.contains(marker), "{snapshot}");
    }
    let id = snapshot
        .split_once("\"workspaceId\":\"")
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0;
    let cursor = snapshot
        .split_once("\"cursor\":\"")
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0;
    let changes = |cursor: &str| format!("/api/workspace/changes?workspaceId={id}&cursor={cursor}");
    let get = |path: &str| http_get(address, path);
    let first = get(&changes("0"));
    assert!(first.contains("cache-control: no-store\r\n"));
    assert!(first.contains("\"resyncRequired\":false"));
    let marker = "\"events\":[{\"kind\":\"status\"}]";
    assert!(first.contains(marker), "{first}");
    let latest = get(&changes(cursor));
    assert!(latest.contains("\"batches\":[]"), "{latest}");
    let second = get(&changes("0"));
    assert_eq!(
        first.split_once("\r\n\r\n").unwrap().1,
        second.split_once("\r\n\r\n").unwrap().1
    );
    assert!(get(snapshot_path).ends_with(&snapshot));
    let future = get(&changes("9007199254740993"));
    assert!(future.contains("\"resyncRequired\":true"), "{future}");
    assert!(
        future.contains(&format!("\"cursor\":\"{cursor}\"")),
        "{future}"
    );
    let malformed = get("/api/workspace/changes?workspaceId=fictional-marker%GG&cursor=0");
    assert!(
        malformed.starts_with("HTTP/1.1 400 Bad Request"),
        "{malformed}"
    );
    assert!(malformed.contains("cache-control: no-store\r\n"));
    assert!(malformed.contains("\"kind\":\"invalid-input\""));
    assert!(!malformed.contains("fictional-marker"));
    let head = http_request(address, "HEAD", snapshot_path, &address.to_string());
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(head.contains("cache-control: no-store\r\n"));
    assert!(head.contains(&format!("content-length: {}\r\n", snapshot.len())));
    assert!(head.ends_with("\r\n\r\n"));
    assert!(get("/api/app-info").contains("\"name\":\"kubesmith\""));
    assert!(get("/healthz").ends_with("\r\n\r\nok"));
    assert!(get("/version").ends_with(&kubesmith_app::version_line()));
    let frontend = get("/");
    if frontend.starts_with("HTTP/1.1 200 OK\r\n") {
        assert!(frontend.contains("cache-control: no-cache\r\n"));
        assert!(frontend.contains("\r\netag: "));
    } else {
        assert!(frontend.starts_with("HTTP/1.1 503 Service Unavailable\r\n"));
        assert!(frontend.contains("the frontend is not embedded"));
    }
    #[cfg(unix)]
    {
        let mut fixture = fixture;
        send_signal(&fixture, "TERM");
        assert_eq!(wait_for_exit(&mut fixture.child).code(), Some(0));
    }
}

#[test]
fn default_start_uses_port_8820_or_names_it_as_busy() {
    // Port 8820 can be free or busy on this machine. The test accepts both cases.
    let mut server = start(&["--web"]);
    let port = server.address.port();
    assert_eq!(server.address.ip().to_string(), "127.0.0.1");
    let stderr = server.stop_and_read_stderr();
    if port == 8820 {
        assert!(!stderr.contains("is busy"), "stderr: {stderr}");
    } else {
        assert!(
            stderr.contains(&format!("port 8820 is busy, using {port}\n")),
            "port {port}, stderr: {stderr}"
        );
    }
}

#[test]
fn listen_flag_listens_on_that_port_of_loopback() {
    const ATTEMPTS: usize = 5;
    for _ in 0..ATTEMPTS {
        let port = free_port();
        match spawn(kubesmith_command(&[
            "--web",
            "--listen",
            &format!("127.0.0.1:{port}"),
        ])) {
            Ok(server) => {
                assert_eq!(server.address.to_string(), format!("127.0.0.1:{port}"));
                assert!(http_get(server.address, "/healthz").ends_with("\r\n\r\nok"));
                return;
            }
            // Another process took the port after `free_port`. Try a new port.
            Err(failure)
                if failure.status.code() == Some(1)
                    && failure.stderr.contains("cannot listen on") => {}
            Err(failure) => panic!("the server did not start: {failure}"),
        }
    }
    panic!("each of {ATTEMPTS} free ports was taken before the binary could bind it");
}

#[test]
fn listen_flag_on_a_busy_port_prints_the_error_and_exits_1() {
    let occupant = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let address = occupant.local_addr().expect("bound listener");
    let (status, stderr) = run_to_exit(&[
        "--web",
        "--listen",
        &format!("127.0.0.1:{}", address.port()),
    ]);
    assert_eq!(status.code(), Some(1));
    assert!(
        stderr.starts_with(&format!("kubesmith: cannot listen on {address}: ")),
        "stderr: {stderr}"
    );
}

#[test]
fn unknown_host_gets_403_and_a_log_line_with_the_flag() {
    let mut server = start(&["--web", "--listen", "127.0.0.1:0"]);
    let port = server.address.port();
    let response = http_get_with_host(
        server.address,
        "/api/app-info",
        &format!("evil.example:{port}"),
    );
    let expected =
        "host evil.example is not allowed; start kubesmith with --allowed-host evil.example";
    assert!(
        response.starts_with("HTTP/1.1 403 Forbidden\r\n"),
        "response: {response}"
    );
    assert!(response.ends_with(expected), "response: {response}");

    let response = http_get_with_host(server.address, "/healthz", &format!("localhost:{port}"));
    assert!(response.ends_with("\r\n\r\nok"), "response: {response}");

    let stderr = server.stop_and_read_stderr();
    assert_eq!(stderr.matches(expected).count(), 1, "stderr: {stderr}");
}

#[test]
fn allowed_host_flag_lets_the_name_pass() {
    let server = start(&[
        "--web",
        "--listen",
        "127.0.0.1:0",
        "--allowed-host",
        "kube.lan",
        "--allowed-host",
        "evil.example",
    ]);
    let host = format!("evil.example:{}", server.address.port());
    let response = http_get_with_host(server.address, "/healthz", &host);
    assert!(
        response.starts_with("HTTP/1.1 200 OK\r\n"),
        "response: {response}"
    );
    assert!(response.ends_with("\r\n\r\nok"), "response: {response}");

    let response = http_get_with_host(server.address, "/healthz", "other.example");
    assert!(
        response.starts_with("HTTP/1.1 403 Forbidden\r\n"),
        "response: {response}"
    );
}

#[cfg(unix)]
#[test]
fn sigterm_stops_the_server_with_exit_0() {
    let mut server = start(&["--web", "--listen", "127.0.0.1:0"]);
    assert!(http_get(server.address, "/healthz").ends_with("\r\n\r\nok"));
    send_signal(&server, "TERM");
    assert_eq!(wait_for_exit(&mut server.child).code(), Some(0));
}

#[cfg(unix)]
#[test]
fn sigint_stops_the_server_with_exit_0() {
    let mut server = start(&["--web", "--listen", "127.0.0.1:0"]);
    assert!(http_get(server.address, "/healthz").ends_with("\r\n\r\nok"));
    send_signal(&server, "INT");
    assert_eq!(wait_for_exit(&mut server.child).code(), Some(0));
}

#[cfg(unix)]
#[test]
fn server_keeps_running_when_it_has_no_free_file_descriptor() {
    // The shell limits the binary to 20 open files. 40 connections use them all up,
    // so the accept loop of the server gets the error EMFILE.
    let mut command = Command::new("sh");
    isolate(&mut command)
        .arg("-c")
        .arg(r#"ulimit -n 20 && exec "$0" --web --listen 127.0.0.1:0"#)
        .arg(env!("CARGO_BIN_EXE_kubesmith"));
    let mut server =
        spawn(command).unwrap_or_else(|failure| panic!("the server did not start: {failure}"));
    let connections: Vec<TcpStream> = (0..40)
        .filter_map(|_| TcpStream::connect(server.address).ok())
        .collect();
    thread::sleep(Duration::from_millis(1500));
    let status = server.child.try_wait().expect("the status is readable");
    assert_eq!(status, None, "the server stopped without file descriptors");

    drop(connections);
    assert!(http_get(server.address, "/healthz").ends_with("\r\n\r\nok"));
}

#[test]
fn server_storage_uses_only_the_ordered_folders_and_warns_in_the_selected_language() {
    use kubesmith_core::i18n::{self, Language};
    let root = tempfile::tempdir().unwrap();
    let path = |name: &str| root.path().join(name);
    let home = path("home");
    for name in [
        "home/.kube/home-file",
        "home/configured/settings-file",
        "private/first/first-file",
        "private/positional/positional-file",
        "private/last/last-file",
        "private/ignored-env",
        "private/ignored-single",
        "home/ignored-settings",
        "home/.kube/ignored.skip",
    ] {
        let file = path(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "kind: Config\n# FICTIONAL_TOKEN\n").unwrap();
    }
    let settings = path("settings.toml");
    for language in Language::ALL {
        let mode = language == Language::Ru;
        let flag = language == Language::De;
        fs::write(&settings,format!("[sources]\nfolders=['~/configured','~/absent']\nfiles=['~/ignored-settings']\n[files]\nread_only={mode}\n")).unwrap();
        let mut command = kubesmith_command(&["-d"]);
        isolate(&mut command);
        command
            .arg(path("private/first"))
            .args(["--web", "--listen", "127.0.0.1:0", "--config"])
            .arg(&settings)
            .args(["--ignore", "*.skip", "--lang", language.code()])
            .arg(path("private/ignored-single"))
            .arg(path("private/positional"))
            .arg("--dir")
            .arg(path("private/last"))
            .arg("--dir")
            .arg(path("private/first"))
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("KUBECONFIG", path("private/ignored-env"));
        if flag {
            command.arg("--read-only");
        }
        let mut server = spawn(command).unwrap_or_else(|failure| panic!("{failure}"));
        let catalog = http_get(server.address, "/api/workspace/storage");
        assert!(catalog.starts_with("HTTP/1.1 200 "));
        assert!(catalog.contains(&format!("\"writable\":{}", !(mode || flag))));
        assert_eq!(catalog.matches("\"label\"").count(), 5);
        let mut rest = catalog.as_str();
        for name in [
            "home-file",
            "settings-file",
            "first-file",
            "positional-file",
            "last-file",
        ] {
            rest = rest.split_once(name).unwrap().1;
        }
        let snapshot = http_get(server.address, "/api/workspace/snapshot");
        assert!(snapshot.contains("\"documents\":[]"));
        let warning = i18n::text("workspace", "browser-storage-warning", language)
            .unwrap()
            .field("message")
            .unwrap();
        let stderr = server.stop_and_read_stderr();
        assert!(stderr.contains(warning));
        for marker in [
            "FICTIONAL_TOKEN",
            "private",
            "ignored-",
            "ignored.skip",
            "absent",
        ] {
            assert!(!catalog.contains(marker));
            assert!(!stderr.contains(marker));
        }
    }
}
