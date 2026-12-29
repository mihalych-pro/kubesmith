//! The bind policy and the run loop of the web server.

use std::fmt;
use std::future::Future;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::time::SystemTime;

use axum::Router;
use kubesmith_app::host::LoadedHost;
use kubesmith_app::workspace::{OwnerError, OwnerStart, WorkspaceOwner};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::{
    i18n::{self, Language},
    settings::LanguageSetting,
};

use crate::frontend::{MISSING_FRONTEND, frontend_is_embedded};
use crate::{AuthPassword, BrowserWorkspace, router_with_password};

/// The address of the web mode when the user gives no address: loopback, port 8820.
pub const DEFAULT_ADDRESS: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8820);

const HISTORY_LIMIT: usize = 100;

/// Where the server listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listen {
    /// Listen on [`DEFAULT_ADDRESS`]. When its port is busy, listen on a free loopback port.
    Default,
    /// Listen on this address only. Port 0 lets the operating system pick a free port.
    Exact(SocketAddr),
}

/// An error that stops the web server.
#[derive(Debug)]
pub enum ServeError {
    /// The server cannot listen on the address.
    Bind {
        /// The address of the failed bind.
        address: SocketAddr,
        /// The error of the operating system.
        source: io::Error,
    },
    /// The runtime, the signal handlers or the connection loop failed.
    Run(io::Error),
    /// A non-loopback listener has no password.
    PasswordRequired { address: SocketAddr },
}

impl fmt::Display for ServeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bind { address, source } => {
                write!(formatter, "cannot listen on {address}: {source}")
            }
            Self::Run(source) => write!(formatter, "the web server failed: {source}"),
            Self::PasswordRequired { address } => {
                write!(formatter, "a password is required for listener {address}")
            }
        }
    }
}

impl std::error::Error for ServeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Bind { source, .. } | Self::Run(source) => Some(source),
            Self::PasswordRequired { .. } => None,
        }
    }
}

/// A bound listener and the port that was busy when the server used another port.
#[derive(Debug)]
struct Bound {
    listener: TcpListener,
    busy_port: Option<u16>,
}

/// Run the web server until Ctrl+C or SIGTERM.
/// `allowed_hosts` holds the host names that the server accepts in addition to the loopback
/// names and IP literals.
/// The function prints `listening on http://ADDR:PORT` on stdout when the server is ready.
/// It prints notes for the user on stderr.
pub fn serve(listen: Listen, allowed_hosts: &[String], host: LoadedHost) -> Result<(), ServeError> {
    serve_with_password(listen, allowed_hosts, host, None)
}

/// Run the web server with an optional Basic authentication password.
pub fn serve_with_password(
    listen: Listen,
    allowed_hosts: &[String],
    host: LoadedHost,
    password: Option<AuthPassword>,
) -> Result<(), ServeError> {
    let language = match host.settings().language().value {
        LanguageSetting::Fixed(language) => language,
        LanguageSetting::System => Language::En,
    };
    let owner = start_owner(host.into_browser_start(), HISTORY_LIMIT, || {
        UnixTime::from(SystemTime::now())
    })?;
    serve_owned(owner, |workspace| {
        ensure_password_for_bind(listen, DEFAULT_ADDRESS, password.as_ref())?;
        let bound = bind(listen, DEFAULT_ADDRESS)?;
        let warning = i18n::text("workspace", "browser-storage-warning", language)
            .and_then(|entry| entry.field("message"))
            .ok_or_else(|| ServeError::Run(io::ErrorKind::InvalidData.into()))?;
        writeln!(io::stderr(), "kubesmith: {warning}").map_err(ServeError::Run)?;
        let runtime = runtime().map_err(ServeError::Run)?;
        runtime
            .block_on(async {
                let shutdown = shutdown_signal()?;
                let start = Start {
                    bound,
                    frontend_embedded: frontend_is_embedded(),
                    routes: router_with_password(allowed_hosts, workspace, password.clone()),
                    announce_stdout: true,
                };
                run(start, shutdown, &mut io::stdout(), &mut io::stderr()).await
            })
            .map_err(ServeError::Run)
    })
}

/// Serve a prepared router without taking ownership of the workspace owner.
/// The caller controls the owner lifetime and the shutdown future.
pub async fn serve_router(
    listen: Listen,
    routes: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), ServeError> {
    serve_router_at(listen, DEFAULT_ADDRESS, routes, shutdown).await
}

/// Serve a prepared router with a caller-provided default address.
pub async fn serve_router_at(
    listen: Listen,
    default_address: SocketAddr,
    routes: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), ServeError> {
    serve_router_at_with_notice(listen, default_address, routes, shutdown, None, true).await
}

/// Serve a prepared router and print a startup notice after the listener binds.
pub async fn serve_router_at_with_notice(
    listen: Listen,
    default_address: SocketAddr,
    routes: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
    notice: Option<String>,
    announce_stdout: bool,
) -> Result<(), ServeError> {
    serve_router_at_with_notice_and_password(
        listen,
        default_address,
        routes,
        shutdown,
        notice,
        announce_stdout,
        None,
    )
    .await
}

/// Serve a prepared router with an optional Basic authentication password.
pub async fn serve_router_at_with_notice_and_password(
    listen: Listen,
    default_address: SocketAddr,
    routes: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
    notice: Option<String>,
    announce_stdout: bool,
    password: Option<AuthPassword>,
) -> Result<(), ServeError> {
    ensure_password_for_bind(listen, default_address, password.as_ref())?;
    let bound = bind(listen, default_address)?;
    let mut stdout: Box<dyn Write + Send> = if announce_stdout {
        Box::new(io::stdout())
    } else {
        Box::new(io::sink())
    };
    let mut stderr = io::stderr();
    if let Some(notice) = notice {
        writeln!(stderr, "kubesmith: {notice}").map_err(ServeError::Run)?;
    }
    run(
        Start {
            bound,
            frontend_embedded: frontend_is_embedded(),
            routes,
            announce_stdout,
        },
        shutdown,
        &mut stdout,
        &mut stderr,
    )
    .await
    .map_err(ServeError::Run)
}

/// Refuse an unprotected wildcard or non-loopback listener before binding it.
fn ensure_password_for_bind(
    listen: Listen,
    default_address: SocketAddr,
    password: Option<&AuthPassword>,
) -> Result<(), ServeError> {
    let address = match listen {
        Listen::Default => default_address,
        Listen::Exact(address) => address,
    };
    if address.ip().is_loopback() || password.is_some() {
        Ok(())
    } else {
        Err(ServeError::PasswordRequired { address })
    }
}

fn start_owner(
    start: OwnerStart,
    history_limit: usize,
    clock: fn() -> UnixTime,
) -> Result<WorkspaceOwner, ServeError> {
    WorkspaceOwner::spawn(start, history_limit, clock).map_err(|error| {
        let kind = match error {
            OwnerError::Thread(kind) => kind,
            _ => io::ErrorKind::Other,
        };
        ServeError::Run(kind.into())
    })
}

fn serve_owned(
    owner: WorkspaceOwner,
    serve: impl FnOnce(BrowserWorkspace) -> Result<(), ServeError>,
) -> Result<(), ServeError> {
    let result = BrowserWorkspace::new(owner.submission())
        .map_err(|_| ServeError::Run(io::ErrorKind::Other.into()))
        .and_then(serve);
    owner.request_stop();
    let joined = owner
        .join()
        .map_err(|_| ServeError::Run(io::ErrorKind::Other.into()));
    result.and(joined)
}

/// Build the runtime of the server: one thread, the IO driver and the timer.
/// The server needs the timer. It waits one second after an accept error, for example EMFILE.
fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
}

/// Bind the listener by the policy of `listen`. `Listen::Default` prefers `default_address`.
fn bind(listen: Listen, default_address: SocketAddr) -> Result<Bound, ServeError> {
    match listen {
        Listen::Default => bind_with_fallback(default_address),
        Listen::Exact(address) => Ok(Bound {
            listener: bind_exact(address)?,
            busy_port: None,
        }),
    }
}

/// Bind `address` once. Any error goes to the caller.
fn bind_exact(address: SocketAddr) -> Result<TcpListener, ServeError> {
    TcpListener::bind(address).map_err(|source| ServeError::Bind { address, source })
}

/// Bind `preferred`. When its port is busy, bind a free port on the same IP address.
fn bind_with_fallback(preferred: SocketAddr) -> Result<Bound, ServeError> {
    match TcpListener::bind(preferred) {
        Ok(listener) => Ok(Bound {
            listener,
            busy_port: None,
        }),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => Ok(Bound {
            listener: bind_exact(SocketAddr::new(preferred.ip(), 0))?,
            busy_port: Some(preferred.port()),
        }),
        Err(source) => Err(ServeError::Bind {
            address: preferred,
            source,
        }),
    }
}

/// What the server knows before it accepts the first connection.
#[derive(Debug)]
struct Start {
    bound: Bound,
    frontend_embedded: bool,
    routes: Router,
    announce_stdout: bool,
}

/// Serve the router on the bound listener until `shutdown` completes.
/// The function writes the address line to `stdout` and the notes for the user to `stderr`.
async fn run<W: Write + ?Sized, E: Write + ?Sized>(
    start: Start,
    shutdown: impl Future<Output = ()> + Send + 'static,
    stdout: &mut W,
    stderr: &mut E,
) -> io::Result<()> {
    start.bound.listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(start.bound.listener)?;
    let address = listener.local_addr()?;
    if !start.frontend_embedded {
        writeln!(stderr, "{MISSING_FRONTEND}")?;
    }
    if let Some(busy_port) = start.bound.busy_port {
        writeln!(stderr, "port {busy_port} is busy, using {}", address.port())?;
    }
    if start.announce_stdout {
        writeln!(stdout, "listening on http://{address}")?;
        stdout.flush()?;
    }
    axum::serve(listener, start.routes)
        .with_graceful_shutdown(shutdown)
        .await
}

/// Install the handlers of SIGINT (Ctrl+C) and SIGTERM.
/// The returned future completes when one of the signals arrives.
#[cfg(unix)]
fn shutdown_signal() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

/// Install the handler of Ctrl+C.
/// The returned future completes when Ctrl+C arrives.
#[cfg(windows)]
fn shutdown_signal() -> io::Result<impl Future<Output = ()>> {
    let mut ctrl_c = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        ctrl_c.recv().await;
    })
}

#[cfg(test)]
mod tests {
    mod browser_transfer;

    use super::*;
    use std::io::Read;
    use std::net::TcpStream;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use axum::extract::Request;
    use axum::middleware::{Next, from_fn};
    use kubesmith_app::workspace::{StartupFailure, StartupState};

    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    /// Occupy a free loopback port. The port stays busy while the listener lives.
    fn occupied_port() -> TcpListener {
        TcpListener::bind((LOOPBACK, 0)).expect("a free loopback port")
    }

    fn port_of(listener: &TcpListener) -> u16 {
        listener.local_addr().expect("bound listener").port()
    }

    #[test]
    fn fallback_bind_picks_a_free_loopback_port_when_the_preferred_port_is_busy() {
        let occupant = occupied_port();
        let busy_port = port_of(&occupant);
        let bound = bind_with_fallback(SocketAddr::new(LOOPBACK, busy_port))
            .expect("the fallback port binds");
        let address = bound.listener.local_addr().expect("bound listener");
        assert_eq!(address.ip(), LOOPBACK);
        assert_ne!(address.port(), busy_port);
        assert_ne!(address.port(), 0);
        assert_eq!(bound.busy_port, Some(busy_port));
    }

    #[test]
    fn exact_bind_of_a_busy_port_returns_the_bind_error() {
        let occupant = occupied_port();
        let address = occupant.local_addr().expect("bound listener");
        let error = bind(Listen::Exact(address), address).expect_err("the port is busy");
        let ServeError::Bind {
            address: failed,
            source,
        } = &error
        else {
            panic!("expected a bind error, got {error:?}");
        };
        assert_eq!(*failed, address);
        assert_eq!(source.kind(), io::ErrorKind::AddrInUse);
        assert!(
            error
                .to_string()
                .starts_with(&format!("cannot listen on {address}: "))
        );
    }

    #[test]
    fn fallback_bind_returns_other_errors_without_a_fallback() {
        // 192.0.2.1 is in TEST-NET-1 (RFC 5737). No local interface has it.
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 8820);
        let error = bind_with_fallback(address).expect_err("the address is not local");
        assert!(matches!(error, ServeError::Bind { address: failed, .. } if failed == address));
    }

    #[test]
    fn default_listen_prefers_the_default_address() {
        let free_port = port_of(&occupied_port());
        let bound = bind(Listen::Default, SocketAddr::new(LOOPBACK, free_port))
            .expect("the free port binds");
        assert_eq!(port_of(&bound.listener), free_port);
        assert_eq!(bound.busy_port, None);
    }

    #[test]
    fn exact_listen_ignores_the_default_address() {
        let wanted = SocketAddr::new(LOOPBACK, 0);
        let occupant = occupied_port();
        let default = occupant.local_addr().expect("bound listener");
        let bound = bind(Listen::Exact(wanted), default).expect("port 0 binds");
        assert_ne!(port_of(&bound.listener), default.port());
        assert_eq!(bound.busy_port, None);
    }

    #[test]
    fn passwordless_loopback_addresses_are_allowed() {
        assert!(
            ensure_password_for_bind(
                Listen::Exact(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)),
                DEFAULT_ADDRESS,
                None
            )
            .is_ok()
        );
        assert!(
            ensure_password_for_bind(
                Listen::Exact(SocketAddr::new(
                    IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
                    0
                )),
                DEFAULT_ADDRESS,
                None
            )
            .is_ok()
        );
    }

    #[test]
    fn passwordless_wildcard_is_rejected_before_listener_creation() {
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
        let error = ensure_password_for_bind(Listen::Exact(address), DEFAULT_ADDRESS, None)
            .expect_err("wildcard listeners need a password");
        assert!(
            matches!(error, ServeError::PasswordRequired { address: failed } if failed == address)
        );
        let listener = TcpListener::bind(address).expect("the gate did not open a listener");
        drop(listener);

        let ipv6 = SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), 0);
        assert!(matches!(
            ensure_password_for_bind(Listen::Exact(ipv6), DEFAULT_ADDRESS, None),
            Err(ServeError::PasswordRequired { address }) if address == ipv6
        ));
    }

    #[test]
    fn passwordless_lan_address_is_rejected() {
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 8820);
        let error = ensure_password_for_bind(Listen::Exact(address), DEFAULT_ADDRESS, None)
            .expect_err("non-loopback listeners need a password");
        assert!(
            matches!(error, ServeError::PasswordRequired { address: failed } if failed == address)
        );
    }

    /// Run the server with a shutdown that is already complete. Return stdout and stderr.
    async fn start_output(start: Start) -> (String, String) {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        run(start, async {}, &mut stdout, &mut stderr)
            .await
            .expect("the server runs");
        (
            String::from_utf8(stdout).expect("stdout is UTF-8"),
            String::from_utf8(stderr).expect("stderr is UTF-8"),
        )
    }

    #[tokio::test]
    async fn start_prints_only_the_address_when_all_is_ready() {
        let address = SocketAddr::new(LOOPBACK, 0);
        let bound = bind(Listen::Exact(address), address).expect("port 0 binds");
        let port = port_of(&bound.listener);
        let start = Start {
            bound,
            frontend_embedded: true,
            routes: crate::router(&[], crate::test_context()),
            announce_stdout: true,
        };
        let (stdout, stderr) = start_output(start).await;
        assert_eq!(stdout, format!("listening on http://127.0.0.1:{port}\n"));
        assert_eq!(stderr, "");
    }

    #[tokio::test]
    async fn start_prints_the_hint_when_the_frontend_is_missing() {
        let address = SocketAddr::new(LOOPBACK, 0);
        let start = Start {
            bound: bind(Listen::Exact(address), address).expect("port 0 binds"),
            frontend_embedded: false,
            routes: crate::router(&[], crate::test_context()),
            announce_stdout: true,
        };
        let (_, stderr) = start_output(start).await;
        assert_eq!(stderr, format!("{MISSING_FRONTEND}\n"));
    }

    #[tokio::test]
    async fn start_names_the_busy_default_port_and_the_port_in_use() {
        let occupant = occupied_port();
        let busy = occupant.local_addr().expect("bound listener");
        let bound = bind(Listen::Default, busy).expect("the fallback port binds");
        let port = port_of(&bound.listener);
        let start = Start {
            bound,
            frontend_embedded: true,
            routes: crate::router(&[], crate::test_context()),
            announce_stdout: true,
        };
        let (stdout, stderr) = start_output(start).await;
        assert_eq!(
            stderr,
            format!("port {} is busy, using {port}\n", busy.port())
        );
        assert_eq!(stdout, format!("listening on http://127.0.0.1:{port}\n"));
    }

    #[test]
    fn runtime_has_a_timer() {
        let runtime = runtime().expect("the runtime builds");
        runtime.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        });
    }

    #[test]
    fn run_error_names_the_cause() {
        let error = ServeError::Run(io::Error::other("no signal handler"));
        assert_eq!(
            error.to_string(),
            "the web server failed: no signal handler"
        );
    }

    fn browser_owner() -> WorkspaceOwner {
        start_owner(
            OwnerStart::Browser {
                settings: crate::test_settings(),
            },
            5,
            || panic!("browser does not load documents"),
        )
        .unwrap()
    }

    #[test]
    fn bind_failure_stops_and_joins_the_started_owner() {
        let occupant = occupied_port();
        let address = occupant.local_addr().unwrap();
        let owner = browser_owner();
        let cache = owner.cache();
        let result = serve_owned(owner, |_| bind(Listen::Exact(address), address).map(drop));
        assert!(
            matches!(result, Err(ServeError::Bind { source, .. }) if source.kind() == io::ErrorKind::AddrInUse)
        );
        assert_eq!(
            cache.snapshot().startup,
            StartupState::Incomplete(StartupFailure::Stopped)
        );
    }

    #[test]
    fn runtime_start_failure_stops_and_joins_the_started_owner() {
        let owner = browser_owner();
        let cache = owner.cache();
        let result = serve_owned(owner, |_| {
            Err(ServeError::Run(io::Error::other(
                "fictional runtime failure",
            )))
        });
        assert!(
            matches!(result, Err(ServeError::Run(source)) if source.to_string() == "fictional runtime failure")
        );
        assert_eq!(
            cache.snapshot().startup,
            StartupState::Incomplete(StartupFailure::Stopped)
        );
    }

    struct ClosedOutput;

    impl Write for ClosedOutput {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn serve_failure_stops_and_joins_the_started_owner() {
        let owner = browser_owner();
        let cache = owner.cache();
        let address = SocketAddr::new(LOOPBACK, 0);
        let result = serve_owned(owner, |read| {
            let start = Start {
                bound: bind(Listen::Exact(address), address)?,
                frontend_embedded: true,
                routes: crate::router(&[], read),
                announce_stdout: true,
            };
            runtime()
                .unwrap()
                .block_on(run(start, async {}, &mut ClosedOutput, &mut Vec::new()))
                .map_err(ServeError::Run)
        });
        assert!(
            matches!(result, Err(ServeError::Run(source)) if source.kind() == io::ErrorKind::BrokenPipe)
        );
        assert_eq!(
            cache.snapshot().startup,
            StartupState::Incomplete(StartupFailure::Stopped)
        );
    }

    const WAIT: Duration = Duration::from_secs(5);

    fn send(address: SocketAddr, path: &str) -> TcpStream {
        let mut connection = TcpStream::connect_timeout(&address, WAIT).unwrap();
        connection.set_read_timeout(Some(WAIT)).unwrap();
        write!(
            connection,
            "GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        connection
    }

    #[test]
    fn tcp_server_reads_without_frontend_and_joins_only_after_in_flight_response() {
        let owner = browser_owner();
        let cache = owner.cache();
        let desired = SocketAddr::new(LOOPBACK, 0);
        let bound = bind(Listen::Exact(desired), desired).unwrap();
        let address = bound.listener.local_addr().unwrap();
        let (shutdown, shutdown_rx) = tokio::sync::oneshot::channel();
        let (release, release_rx) = tokio::sync::oneshot::channel();
        let release_rx = Arc::new(Mutex::new(Some(release_rx)));
        let (started, started_rx) = mpsc::channel();
        let (draining, draining_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            serve_owned(owner, |read| {
                let routes = crate::with_checks(
                    crate::routes(|_| None, read),
                    crate::AllowedHosts::default(),
                )
                .layer(from_fn(move |request: Request, next: Next| {
                    let release_rx = Arc::clone(&release_rx);
                    let started = started.clone();
                    async move {
                        if request.uri().path() == "/api/workspace/snapshot" {
                            let wait = release_rx.lock().unwrap().take().unwrap();
                            started.send(()).unwrap();
                            let _ = wait.await;
                        }
                        next.run(request).await
                    }
                }));
                let start = Start {
                    bound,
                    frontend_embedded: false,
                    routes,
                    announce_stdout: true,
                };
                let stop = async move {
                    let _ = shutdown_rx.await;
                    let _ = draining.send(());
                };
                runtime()
                    .unwrap()
                    .block_on(run(start, stop, &mut Vec::new(), &mut Vec::new()))
                    .map_err(ServeError::Run)
            })
        });
        let mut frontend = String::new();
        send(address, "/").read_to_string(&mut frontend).unwrap();
        assert!(frontend.starts_with("HTTP/1.1 503 Service Unavailable\r\n"));
        assert!(frontend.ends_with(MISSING_FRONTEND));
        let mut request = send(address, "/api/workspace/snapshot");
        started_rx.recv_timeout(WAIT).unwrap();
        shutdown.send(()).unwrap();
        draining_rx.recv_timeout(WAIT).unwrap();
        assert_ne!(
            cache.snapshot().startup,
            StartupState::Incomplete(StartupFailure::Stopped)
        );
        release.send(()).unwrap();
        let mut reply = String::new();
        request.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(reply.contains("cache-control: no-store\r\n"));
        let (_, body) = reply.split_once("\r\n\r\n").unwrap();
        let snapshot: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(snapshot["mode"], "browser");
        assert_eq!(snapshot["sources"], serde_json::json!([]));
        server.join().unwrap().unwrap();
        assert_eq!(
            cache.snapshot().startup,
            StartupState::Incomplete(StartupFailure::Stopped)
        );
    }
}
