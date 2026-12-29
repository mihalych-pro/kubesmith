//! The `kubesmith` binary.

use std::io::IsTerminal;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use axum::Router;
use kubesmith_app::host::{HostInputs, LoadedHost};
use kubesmith_app::workspace::WorkspaceOwner;
use kubesmith_core::cli::{KubesmithArgs, McpListen};
use kubesmith_core::i18n::{self, Language};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::settings::LanguageSetting;
use tokio_util::sync::CancellationToken;

mod mcp;
mod screen;
pub mod shell;
mod terminal;
mod terminal_theme;

/// The exit code of a usage error.
const USAGE_EXIT_CODE: u8 = 2;

/// The exit code of an error at start or at run time.
const ERROR_EXIT_CODE: u8 = 1;
const HISTORY_LIMIT: usize = 100;

/// The message when the terminal interface has no terminal.
const NO_TERMINAL: &str =
    "kubesmith: the terminal UI needs a terminal; use --web or --mcp for a non-terminal mode";

fn main() -> ExitCode {
    let args = match KubesmithArgs::try_parse_process() {
        Ok(args) => args,
        Err(error) => {
            // A failed write, for example to a closed pipe, cannot be reported.
            let _ = error.print();
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(USAGE_EXIT_CODE));
        }
    };
    let language = args.common.lang.unwrap_or(Language::En);
    if let Err(error) = args.validate_modes_for(language) {
        eprintln!("kubesmith: {error}");
        return ExitCode::from(USAGE_EXIT_CODE);
    }
    let loaded = match HostInputs::from_process(args.common.clone()).load() {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("kubesmith: {error}");
            return ExitCode::from(USAGE_EXIT_CODE);
        }
    };
    for problem in loaded.settings().problems() {
        eprintln!("kubesmith: warning: {problem}");
    }
    if args.web || args.mcp || args.mcp_listen.is_some() {
        return run_services(&args, loaded);
    }
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        eprintln!("{NO_TERMINAL}");
        return ExitCode::from(ERROR_EXIT_CODE);
    }
    terminal::run(loaded)
}

/// Return where the web mode listens for the web flags of `args`.
fn web_listen(args: &KubesmithArgs) -> kubesmith_web::Listen {
    match args.listen {
        Some(address) => kubesmith_web::Listen::Exact(address),
        None => kubesmith_web::Listen::Default,
    }
}

/// Return the network MCP listener requested by the command line.
fn mcp_listen(args: &KubesmithArgs) -> Option<kubesmith_web::Listen> {
    args.mcp_listen.map(|listen| match listen {
        McpListen::Exact(address) => kubesmith_web::Listen::Exact(address),
        McpListen::Default => {
            let ip = args
                .listen
                .map(|address| address.ip())
                .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
            kubesmith_web::Listen::Exact(SocketAddr::new(ip, 8821))
        }
    })
}

/// Resolve the one password shared by web and network MCP listeners.
fn web_password(args: &KubesmithArgs, loaded: &LoadedHost) -> Option<kubesmith_web::AuthPassword> {
    args.web_password
        .clone()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var("KUBESMITH_WEB_PASSWORD")
                .ok()
                .filter(|value| !value.is_empty())
        })
        .or_else(|| {
            loaded
                .settings()
                .web_password()
                .value
                .map(|value| value.expose().to_owned())
        })
        .and_then(kubesmith_web::AuthPassword::new)
}

/// Run the selected non-terminal capabilities with one workspace owner.
fn run_services(args: &KubesmithArgs, loaded: LoadedHost) -> ExitCode {
    let web_warning = if args.web {
        let language = match loaded.settings().language().value {
            LanguageSetting::Fixed(language) => language,
            LanguageSetting::System => Language::En,
        };
        Some(
            i18n::text("workspace", "browser-storage-warning", language)
                .and_then(|entry| entry.field("message"))
                .map(str::to_owned)
                .ok_or("browser storage warning is unavailable"),
        )
    } else {
        None
    };
    let web_warning = match web_warning {
        Some(Ok(warning)) => Some(warning),
        Some(Err(error)) => {
            eprintln!("kubesmith: {error}");
            return ExitCode::from(ERROR_EXIT_CODE);
        }
        None => None,
    };
    let password = web_password(args, &loaded);
    let start = if args.web {
        loaded.into_browser_start()
    } else {
        loaded.into_owner_start()
    };
    let owner =
        match WorkspaceOwner::spawn(start, HISTORY_LIMIT, || UnixTime::from(SystemTime::now())) {
            Ok(owner) => owner,
            Err(error) => {
                eprintln!("kubesmith: cannot start workspace owner: {error:?}");
                return ExitCode::from(ERROR_EXIT_CODE);
            }
        };
    let cancellation = CancellationToken::new();
    let result = match tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime.block_on(run_services_async(
            args,
            &owner,
            cancellation.clone(),
            web_warning,
            password,
        )),
        Err(error) => Err(format!("cannot start MCP runtime: {error}")),
    };
    cancellation.cancel();
    owner.request_stop();
    let joined = owner.join();
    match result.and(joined.map_err(|_| "workspace owner failed to join".to_owned())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("kubesmith: {error}");
            ExitCode::from(ERROR_EXIT_CODE)
        }
    }
}

async fn run_services_async(
    args: &KubesmithArgs,
    owner: &WorkspaceOwner,
    cancellation: CancellationToken,
    web_warning: Option<String>,
    password: Option<kubesmith_web::AuthPassword>,
) -> Result<(), String> {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(3);
    let mut tasks = Vec::new();
    let submission = owner.submission();
    let folders: mcp::FolderRegistry = Arc::new(Mutex::new(Vec::new()));

    if args.web {
        let web_password = password.clone();
        let workspace = kubesmith_web::BrowserWorkspace::new(submission.clone())
            .map_err(|error| format!("cannot prepare web workspace: {error}"))?;
        let routes = kubesmith_web::router_with_password(
            &args.allowed_hosts,
            workspace,
            web_password.clone(),
        );
        let listen = web_listen(args);
        let announce_stdout = !args.mcp;
        let shutdown = cancellation.clone().cancelled_owned();
        let sender = sender.clone();
        tasks.push(tokio::spawn(async move {
            let result = kubesmith_web::serve_router_at_with_notice_and_password(
                listen,
                kubesmith_web::DEFAULT_ADDRESS,
                routes,
                shutdown,
                web_warning,
                announce_stdout,
                web_password,
            )
            .await
            .map_err(|error| error.to_string());
            let _ = sender.send(result).await;
        }));
    }

    if let Some(listen) = mcp_listen(args) {
        let mcp_password = password.clone();
        let service = mcp::streamable_http_service_with_registry(
            Some(submission.clone()),
            cancellation.clone(),
            &args.allowed_hosts,
            folders.clone(),
        );
        let routes = kubesmith_web::with_host_checks_and_password(
            &args.allowed_hosts,
            Router::new().route_service("/mcp", service),
            mcp_password.clone(),
        );
        let shutdown = cancellation.clone().cancelled_owned();
        let announce_stdout = !args.mcp;
        let sender = sender.clone();
        tasks.push(tokio::spawn(async move {
            let result = kubesmith_web::serve_router_at_with_notice_and_password(
                listen,
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8821),
                routes,
                shutdown,
                None,
                announce_stdout,
                mcp_password,
            )
            .await
            .map_err(|error| error.to_string());
            let _ = sender.send(result).await;
        }));
    }

    if args.mcp {
        let sender = sender.clone();
        let shutdown = cancellation.clone();
        let submission = submission.clone();
        let folders = folders.clone();
        tasks.push(tokio::spawn(async move {
            let result = mcp::serve_stdio_with_registry(submission, shutdown, folders).await;
            let _ = sender.send(result).await;
        }));
    }
    drop(sender);

    let result = tokio::select! {
        result = receiver.recv() => result.unwrap_or(Ok(())),
        signal = shutdown_signal() => signal,
    };
    cancellation.cancel();
    for task in tasks {
        let _ = task.await;
    }
    result
}

#[cfg(unix)]
async fn shutdown_signal() -> Result<(), String> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut interrupt = signal(SignalKind::interrupt())
        .map_err(|error| format!("signal handler failed: {error}"))?;
    let mut terminate = signal(SignalKind::terminate())
        .map_err(|error| format!("signal handler failed: {error}"))?;
    tokio::select! {
        _ = interrupt.recv() => Ok(()),
        _ = terminate.recv() => Ok(()),
    }
}

#[cfg(not(unix))]
async fn shutdown_signal() -> Result<(), String> {
    tokio::signal::ctrl_c()
        .await
        .map_err(|error| format!("signal handler failed: {error}"))
}
