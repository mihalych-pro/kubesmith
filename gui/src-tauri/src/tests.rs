use super::*;

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use kubesmith_app::host::HostInputs;
use kubesmith_core::cli::{CliPath, CliPaths, CommonArgs};
use kubesmith_core::settings::{Platform, SearchEnv};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::{Manager, webview::InvokeRequest};

const WAIT: Duration = Duration::from_secs(10);
const CONFIG: &str = "apiVersion: v1\nkind: Config\nusers: [{name: reader, user: {}}]\n";

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.path().join(relative)
    }

    fn write(&self, relative: &str, content: &str) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn load(&self, args: CommonArgs, env_file: Option<PathBuf>) -> LoadedHost {
        let search = SearchEnv {
            home: Some(self.path("home")),
            xdg_config_home: Some(self.path("xdg").into_os_string()),
            xdg_config_dirs: Some(self.path("dirs").into_os_string()),
            system_folder: Some(self.path("etc")),
            ..SearchEnv::new(Platform::Unix)
        };
        HostInputs::new(args, search, env_file.map(PathBuf::into_os_string))
            .load()
            .unwrap()
    }

    fn owner(&self) -> WorkspaceOwner {
        start_owner(self.load(CommonArgs::default(), None), 10, clock).unwrap()
    }
}

fn clock() -> UnixTime {
    UnixTime(1_796_900_000)
}

fn ipc_window(read: WorkspaceReadContext) -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let app = commands::register(mock_builder())
        .manage(read)
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = WebviewWindowBuilder::new(app.handle(), "main", Default::default())
        .build()
        .unwrap();
    (app, window)
}

fn settings_ipc_window(owner: &WorkspaceOwner) -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let app = commands::register(mock_builder())
        .manage(kubesmith_app::commands::SettingsContext::new(
            owner.submission(),
        ))
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = WebviewWindowBuilder::new(app.handle(), "main", Default::default())
        .build()
        .unwrap();
    (app, window)
}

fn invoke(
    window: &WebviewWindow<MockRuntime>,
    command: &str,
    body: InvokeBody,
) -> Result<Value, Value> {
    let url = if cfg!(target_os = "windows") {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().unwrap(),
            body,
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
    )
    .map(|body| body.deserialize().unwrap())
}

#[test]
fn commands_dispatch_through_tauri_with_trusted_context_and_string_counters() {
    let home = Home::new();
    home.write("home/.kube/config", CONFIG);
    let owner = home.owner();
    let (_app, window) = ipc_window(WorkspaceReadContext::new(
        owner.cache(),
        WorkspaceReadScope::Desktop,
    ));
    let snapshot = invoke(
        &window,
        "workspace_snapshot",
        InvokeBody::Json(json!({"scope":"browser"})),
    )
    .unwrap();
    assert_eq!(snapshot["mode"], "local");
    let id = snapshot["workspaceId"].as_str().unwrap();
    let cursor = snapshot["cursor"].as_str().unwrap();
    let normal = invoke(
        &window,
        "workspace_changes",
        InvokeBody::Json(json!({"workspaceId": id, "cursor": cursor})),
    )
    .unwrap();
    assert_eq!(normal["workspaceId"], id);
    assert!(normal["cursor"].is_string());
    assert_eq!(normal["resyncRequired"], false);
    for cursor in ["9007199254740993", "18446744073709551615"] {
        let result = invoke(
            &window,
            "workspace_changes",
            InvokeBody::Json(json!({"workspaceId":id, "cursor":cursor, "scope":"browser"})),
        )
        .unwrap();
        assert_eq!(result["workspaceId"], id);
        assert!(result["cursor"].is_string());
        assert_eq!(result["resyncRequired"], true);
        assert_eq!(result["batches"], json!([]));
    }
    let unknown = invoke(
        &window,
        "workspace_changes",
        InvokeBody::Json(json!({"workspaceId":"unknown opaque identifier", "cursor":"0"})),
    )
    .unwrap();
    assert_eq!(unknown["resyncRequired"], true);
    assert_eq!(
        invoke(&window, "app_info", InvokeBody::default()).unwrap(),
        json!({"name":"kubesmith","version":kubesmith_app::VERSION})
    );
    owner.join().unwrap();
}

#[test]
fn malformed_envelopes_return_the_shared_error_through_tauri_dispatch() {
    let home = Home::new();
    let owner = home.owner();
    let (_app, window) = ipc_window(WorkspaceReadContext::new(
        owner.cache(),
        WorkspaceReadScope::Desktop,
    ));
    let id = owner.cache().snapshot().workspace_id().token();
    let expected =
        json!({"kind":"invalid-input","message":"The workspace ID or changes cursor is invalid."});
    let bodies = [
        json!({"workspaceId":id}),
        json!({"cursor":"0"}),
        json!({"workspaceId":7,"cursor":"0"}),
        json!({"workspaceId":id,"cursor":true}),
        json!({"workspaceId":id,"cursor":9007199254740993_u64}),
        json!({"workspaceId":id,"cursor":{"private":"fictional-marker"}}),
        json!({"workspaceId":id,"cursor":["fictional-marker"]}),
        json!({"workspaceId":id,"cursor":null}),
        json!({"workspaceId":id,"cursor":"18446744073709551616"}),
        json!({"workspaceId":id,"cursor":"00"}),
        json!([]),
        json!("fictional-marker"),
        Value::Null,
    ];
    for body in bodies
        .into_iter()
        .map(InvokeBody::Json)
        .chain([InvokeBody::Raw(b"fictional-marker".to_vec())])
    {
        assert_eq!(
            invoke(&window, "workspace_changes", body).unwrap_err(),
            expected
        );
    }
    owner.join().unwrap();
}

#[test]
fn settings_commands_use_the_host_context_and_opaque_revisions() {
    let home = Home::new();
    let owner = home.owner();
    let (_app, window) = settings_ipc_window(&owner);
    let detail = invoke(&window, "settings_detail", InvokeBody::default()).unwrap();
    let revision = detail["revision"].as_str().unwrap().to_owned();
    let changed = invoke(
        &window,
        "settings_set",
        InvokeBody::Json(json!({
            "revision": revision,
            "key": "theme-mode",
            "value": {"kind": "theme", "value": "dark"}
        })),
    )
    .unwrap();
    assert!(changed["revision"].as_str().unwrap() != detail["revision"].as_str().unwrap());
    assert_eq!(changed["changes"][0]["key"], "theme-mode");
    let current = changed["revision"].as_str().unwrap();
    let cancelled = invoke(
        &window,
        "settings_cancel",
        InvokeBody::Json(json!({"revision": current})),
    )
    .unwrap();
    assert!(cancelled["changes"].as_array().unwrap().is_empty());
    let error = invoke(
        &window,
        "settings_apply",
        InvokeBody::Json(json!({"revision": 7})),
    )
    .expect_err("malformed settings input is rejected");
    assert_eq!(error["kind"], "invalid-input");
    owner.join().unwrap();
}

fn window_context() -> Context<MockRuntime> {
    let mut context: Context<MockRuntime> = mock_context(noop_assets());
    context
        .config_mut()
        .app
        .windows
        .push(tauri::utils::config::WindowConfig {
            create: false,
            title: "Test main window".into(),
            ..Default::default()
        });
    context
}

fn assert_stopped(cache: &kubesmith_app::workspace::WorkspaceCache) {
    assert_eq!(
        cache.snapshot().startup,
        StartupState::Incomplete(StartupFailure::Stopped)
    );
}

#[test]
fn normal_window_close_returns_zero_after_stopping_and_joining_owner() {
    let home = Home::new();
    let owner = home.owner();
    let cache = owner.cache();
    let result = run_app(
        owner,
        mock_builder(),
        window_context(),
        |app| {
            let window = create_main_window(app)?;
            window.close().unwrap();
            Ok(())
        },
        |_, _| panic!("normal close does not request an error exit"),
    );
    assert_eq!(result, Ok(0));
    assert_stopped(&cache);
}

#[test]
fn build_failure_returns_a_typed_error_after_stopping_and_joining_owner() {
    let _clock_test = CLOCK_TEST.lock().unwrap();
    let home = Home::new();
    home.write("home/.kube/config", CONFIG);
    let (waiting, resume) = pause_next_clock();
    let owner = start_owner(home.load(CommonArgs::default(), None), 10, paused_clock).unwrap();
    let cache = owner.cache();
    waiting.recv_timeout(WAIT).unwrap();
    let (failed, failure) = mpsc::channel();
    let (returned, result) = mpsc::channel();
    let runner = std::thread::spawn(move || {
        let plugin = tauri::plugin::Builder::<MockRuntime>::new("test-build-failure")
            .setup(move |_, _| {
                failed.send(()).unwrap();
                Err(std::io::Error::other("fictional build failure").into())
            })
            .build();
        let status = run_app(
            owner,
            mock_builder().plugin(plugin),
            window_context(),
            |_| panic!("setup must not run after build failure"),
            |_, _| panic!("build failure does not have a running event loop"),
        );
        returned.send(status).unwrap();
    });
    failure.recv_timeout(WAIT).unwrap();
    let early = result.recv_timeout(Duration::from_millis(100));
    resume.send(()).unwrap();
    assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
    assert_eq!(
        result.recv_timeout(WAIT).unwrap(),
        Err(DesktopError::AppBuild)
    );
    runner.join().unwrap();
    assert_stopped(&cache);
}

fn mock_request_exit(app: &AppHandle<MockRuntime>, code: i32) {
    app.state::<Arc<AtomicI32>>().store(code, Ordering::Relaxed);
    // Close a mock window to make the mock loop return.
    let window = WebviewWindowBuilder::new(app, "mock-exit", Default::default())
        .build()
        .unwrap();
    window.close().unwrap();
}

#[test]
fn window_creation_errors_request_exit_and_join_without_setup_error() {
    for (open, expected) in [
        (
            missing_main_window as fn(&App<MockRuntime>) -> Result<(), DesktopError>,
            DesktopError::MissingMainWindow,
        ),
        (injected_window_error, DesktopError::WindowBuild),
    ] {
        let home = Home::new();
        let owner = home.owner();
        let cache = owner.cache();
        let exit_code = Arc::new(AtomicI32::new(0));
        let result = run_app(
            owner,
            mock_builder().manage(Arc::clone(&exit_code)),
            mock_context(noop_assets()),
            open,
            mock_request_exit,
        );
        assert_eq!(result, Err(expected));
        assert_eq!(exit_code.load(Ordering::Relaxed), RUNTIME_FAILURE_EXIT_CODE);
        assert_stopped(&cache);
    }
}

fn missing_main_window(app: &App<MockRuntime>) -> Result<(), DesktopError> {
    create_main_window(app).map(drop)
}

fn injected_window_error(_: &App<MockRuntime>) -> Result<(), DesktopError> {
    Err(DesktopError::WindowBuild)
}

struct ClockPause {
    entered: Sender<()>,
    resume: Receiver<()>,
}

static NEXT_CLOCK_PAUSE: Mutex<Option<ClockPause>> = Mutex::new(None);
static CLOCK_TEST: Mutex<()> = Mutex::new(());

fn pause_next_clock() -> (Receiver<()>, Sender<()>) {
    let (entered, waiting) = mpsc::channel();
    let (resume, paused) = mpsc::channel();
    *NEXT_CLOCK_PAUSE.lock().unwrap() = Some(ClockPause {
        entered,
        resume: paused,
    });
    (waiting, resume)
}

fn paused_clock() -> UnixTime {
    let pause = NEXT_CLOCK_PAUSE.lock().unwrap().take();
    if let Some(pause) = pause {
        pause.entered.send(()).unwrap();
        pause.resume.recv_timeout(WAIT).unwrap();
    }
    clock()
}

#[test]
fn desktop_owner_eagerly_loads_all_groups_and_ipc_returns_while_loading_is_paused() {
    let _clock_test = CLOCK_TEST.lock().unwrap();
    let home = Home::new();
    let home_file = home.write("home/.kube/config", CONFIG);
    let settings_file = home.write("home/settings/config", CONFIG);
    let environment_file = home.write("environment/config", CONFIG);
    let cli_file = home.write("cli/config", CONFIG);
    let config = home.write(
        "settings.toml",
        "[sources]\nfiles = ['~/settings/config']\n",
    );
    let loaded = home.load(
        CommonArgs {
            config: Some(config),
            paths: CliPaths(vec![CliPath::File(cli_file.clone())]),
            ..Default::default()
        },
        Some(environment_file.clone()),
    );

    let (waiting, resume) = pause_next_clock();
    let owner = start_owner(loaded, 10, paused_clock).unwrap();
    let cache = owner.cache();
    waiting.recv_timeout(WAIT).unwrap();

    let read = WorkspaceReadContext::new(cache.clone(), WorkspaceReadScope::Desktop);
    let (finished, result) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let (_app, window) = ipc_window(read);
        let snapshot = invoke(&window, "workspace_snapshot", InvokeBody::default()).unwrap();
        let changes = invoke(
            &window,
            "workspace_changes",
            InvokeBody::Json(json!({
                "workspaceId": snapshot["workspaceId"], "cursor": "0"
            })),
        )
        .unwrap();
        finished.send((snapshot, changes)).unwrap();
    });
    let response = result.recv_timeout(WAIT);
    resume.send(()).unwrap();
    let (snapshot, changes) =
        response.expect("both response bodies arrive before releasing the owner");
    reader.join().unwrap();
    assert_eq!(snapshot["startup"]["kind"], "loading");
    assert_eq!(snapshot["documents"], json!([]));
    assert_eq!(changes["workspaceId"], snapshot["workspaceId"]);
    assert_eq!(changes["cursor"], snapshot["cursor"]);
    assert!(!changes["batches"].as_array().unwrap().is_empty());

    let deadline = Instant::now() + WAIT;
    let ready = loop {
        let snapshot = cache.snapshot();
        if snapshot.startup == StartupState::Ready {
            break snapshot;
        }
        assert!(Instant::now() < deadline, "the owner did not become ready");
        std::thread::sleep(Duration::from_millis(5));
    };
    let found: Vec<_> = ready
        .projection
        .sources
        .iter()
        .map(|source| source.display_path.as_ref().unwrap())
        .collect();
    assert_eq!(
        found,
        [&home_file, &settings_file, &environment_file, &cli_file]
    );
    assert_eq!(ready.projection.documents.len(), 4);
    owner.join().unwrap();
}

mod file_actions;
