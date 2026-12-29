//! Tests that run the real `kubesmith` binary and check its output and exit code.
//!
//! Each run gets a new temporary home and XDG folders, so no test reads the
//! real settings or `~/.kube`.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

const NO_TERMINAL: &str =
    "kubesmith: the terminal UI needs a terminal; use --web or --mcp for a non-terminal mode\n";

/// A temporary home for one run of the binary.
struct Home {
    root: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().expect("temporary folder"),
        }
    }

    /// Write `text` to the user settings file and return its path.
    fn write_settings(&self, text: &str) -> std::path::PathBuf {
        let path = self.root.path().join("config/kubesmith/config.toml");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(&path, text).expect("settings file");
        path
    }

    /// Return the command of the binary with `args` and the environment of
    /// this home. Stdin reads nothing and stdout is a pipe, so the binary has
    /// no terminal.
    fn command<S: AsRef<OsStr>>(&self, args: &[S]) -> Command {
        let root = self.root.path();
        let binary = root.join("bin/kubesmith");
        std::fs::create_dir_all(binary.parent().expect("binary parent")).expect("binary folder");
        std::fs::copy(env!("CARGO_BIN_EXE_kubesmith"), &binary).expect("isolated binary");
        let config = root.join("config/kubesmith/config.toml");
        if !config.exists() {
            std::fs::create_dir_all(config.parent().expect("settings parent"))
                .expect("settings folder");
            std::fs::write(&config, "").expect("isolated settings");
        }
        let mut command = Command::new(binary);
        command
            .args(args)
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_CONFIG_DIRS", root.join("config-dirs"))
            .env("KUBESMITH_SYSTEM_CONFIG_DIR", root.join("system-config"))
            .env("KUBESMITH_CONFIG", config)
            .env_remove("KUBECONFIG")
            .stdin(Stdio::null());
        command
    }

    fn run<S: AsRef<OsStr>>(&self, args: &[S]) -> Output {
        self.command(args).output().expect("the binary starts")
    }
}

/// Run the binary with `args` in a new temporary home.
fn kubesmith(args: &[&str]) -> Output {
    Home::new().run(args)
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout is UTF-8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr is UTF-8")
}

fn version_output() -> String {
    format!("kubesmith {}\n", kubesmith_core::VERSION)
}

#[test]
fn long_version_flag_prints_version_on_stdout_and_exits_0() {
    let output = kubesmith(&["--version"]);
    assert_eq!(stdout(&output), version_output());
    assert_eq!(stderr(&output), "");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn short_version_flag_prints_version_on_stdout_and_exits_0() {
    let output = kubesmith(&["-V"]);
    assert_eq!(stdout(&output), version_output());
    assert_eq!(stderr(&output), "");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn version_flag_wins_over_a_path_before_or_after_it() {
    for args in [["--version", "extra"], ["extra", "--version"]] {
        let output = kubesmith(&args);
        assert_eq!(stdout(&output), version_output(), "{args:?}");
        assert_eq!(output.status.code(), Some(0), "{args:?}");
    }
}

#[test]
fn help_prints_on_stdout_and_exits_0() {
    for flag in ["--help", "-h"] {
        let output = kubesmith(&[flag]);
        assert!(
            stdout(&output).contains("Usage: kubesmith"),
            "{}",
            stdout(&output)
        );
        assert_eq!(stderr(&output), "");
        assert_eq!(output.status.code(), Some(0));
    }
}

#[test]
fn usage_errors_print_nothing_on_stdout_name_the_flag_and_exit_2() {
    let cases: [(&[&str], &str); 4] = [
        (&["--bogus"], "--bogus"),
        (&["--no-env"], "--no-env"),
        (&["--mcp-listen", "127.0.0.1"], "--mcp-listen"),
        (&["--theme", "blue"], "blue"),
    ];
    for (args, named) in cases {
        let output = kubesmith(args);
        assert_eq!(stdout(&output), "", "stdout of {args:?}");
        let message = stderr(&output);
        assert!(message.contains(named), "stderr of {args:?}: {message}");
        assert!(
            message.starts_with("error: "),
            "stderr of {args:?}: {message}"
        );
        assert_eq!(output.status.code(), Some(2), "exit code of {args:?}");
    }
}

#[test]
fn web_rejects_file_in_both_flag_orders_before_binding() {
    for flag in ["-f", "--file"] {
        for args in [
            ["--web", flag, "a.yaml", "--listen", "127.0.0.1:0"],
            [flag, "a.yaml", "--web", "--listen", "127.0.0.1:0"],
        ] {
            let output = kubesmith(&args);
            let message = stderr(&output);
            assert_eq!(stdout(&output), "", "{args:?}");
            assert_eq!(output.status.code(), Some(2), "{args:?}: {message}");
            for expected in ["--web", "--file", "cannot be used with"] {
                assert!(message.contains(expected), "{args:?}: {message}");
            }
        }
    }
}

#[test]
fn local_file_and_path_flags_reach_terminal_mode() {
    let output = kubesmith(&["-f", "a.yaml", "--dir", "team", "b.yaml"]);
    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), NO_TERMINAL);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn no_arguments_without_a_terminal_print_the_error_and_exit_1() {
    let output = kubesmith(&[]);
    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), NO_TERMINAL);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn settings_path_with_a_wrong_extension_exits_2_and_names_the_path() {
    let output = kubesmith(&["--config", "settings.json"]);
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "kubesmith: settings file settings.json has an unsupported extension, expected .toml, .yaml or .yml\n"
    );
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn settings_path_of_the_environment_with_a_wrong_extension_exits_2() {
    let home = Home::new();
    let output = home
        .command::<&str>(&[])
        .env("KUBESMITH_CONFIG", "settings.json")
        .output()
        .expect("the binary starts");
    assert!(stderr(&output).contains("settings.json"));
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn explicit_settings_flag_wins_over_the_environment_before_terminal_mode() {
    let home = Home::new();
    let config = home.write_settings("[general]\nlanguage = 'de'\n");
    let output = home
        .command(&[Path::new("--config"), &config])
        .env("KUBESMITH_CONFIG", "ignored.json")
        .output()
        .expect("the binary starts");
    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), NO_TERMINAL);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn wrong_settings_value_is_a_warning_and_the_start_goes_on() {
    let home = Home::new();
    let file = home.write_settings("[files]\nmax_depth = 0\n");
    let output = home.run::<&str>(&[]);
    let message = stderr(&output);
    let warning = format!(
        "kubesmith: warning: {}, key files.max_depth: ",
        file.display()
    );
    assert!(message.starts_with(&warning), "{message}");
    assert!(message.ends_with(NO_TERMINAL), "{message}");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn adjacent_settings_do_not_change_isolated_cli_output() {
    let home = Home::new();
    let adjacent = home.root.path().join("bin/kubesmith.toml");
    std::fs::create_dir_all(adjacent.parent().expect("binary parent")).expect("binary folder");
    std::fs::write(&adjacent, "[files]\nmax_depth = 0\n").expect("adjacent settings");
    let output = home.run::<&str>(&[]);
    assert_eq!(stderr(&output), NO_TERMINAL);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn missing_settings_file_of_the_flag_gives_no_warning() {
    let home = Home::new();
    let missing = home.root.path().join("nowhere/kubesmith.toml");
    let output = home.run(&[Path::new("--config"), &missing]);
    assert_eq!(stderr(&output), NO_TERMINAL);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn mcp_stdio_performs_initialize_and_exits_after_eof() {
    let home = Home::new();
    let mut child = home
        .command(&["--mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the MCP binary starts");
    let initialize = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
    let mut request = initialize.to_vec();
    request.push(b'\n');
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(&request)
        .expect("initialize is sent");
    let mut stdout = Vec::new();
    child
        .stdout
        .take()
        .expect("stdout is piped")
        .read_to_end(&mut stdout)
        .expect("stdout is readable");
    let status = child.wait().expect("the MCP process exits after EOF");
    let mut stderr = Vec::new();
    child
        .stderr
        .take()
        .expect("stderr is piped")
        .read_to_end(&mut stderr)
        .expect("stderr is readable");
    assert!(status.success(), "status {status:?}, stderr {stderr:?}");
    let text = String::from_utf8(stdout).expect("MCP output is UTF-8");
    assert!(text.contains("\"name\":\"kubesmith\""), "{text}");
    assert!(text.contains("\"capabilities\""), "{text}");
}

#[test]
fn combined_web_and_mcp_keeps_stdout_as_mcp_protocol() {
    let home = Home::new();
    let mut child = home
        .command(&[
            "--web",
            "--listen",
            "127.0.0.1:0",
            "--mcp",
            "--mcp-listen",
            "127.0.0.1:0",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the combined binary starts");
    let initialize = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
    let mut request = initialize.to_vec();
    request.push(b'\n');
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(&request)
        .expect("initialize is sent");
    let mut stdout = Vec::new();
    child
        .stdout
        .take()
        .expect("stdout is piped")
        .read_to_end(&mut stdout)
        .expect("stdout is readable");
    let status = child.wait().expect("the combined process exits after EOF");
    assert!(status.success(), "status {status:?}");
    let text = String::from_utf8(stdout).expect("MCP output is UTF-8");
    let first = text.lines().next().expect("MCP response line");
    assert!(first.starts_with('{'), "stdout was not JSON: {text}");
    assert!(!text.contains("listening on http://"), "{text}");
}

#[test]
fn mcp_file_tools_use_masking_revisions_and_size_limits() {
    let home = Home::new();
    let file = home.root.path().join("fictional.yaml");
    std::fs::write(
        &file,
        "apiVersion: v1\nkind: Config\nclusters:\n- name: demo\n  cluster:\n    server: https://example.invalid\nusers:\n- name: demo\n  user:\n    token: FICTIONAL_TOKEN\ncontexts:\n- name: demo\n  context:\n    cluster: demo\n    user: demo\ncurrent-context: demo\n",
    )
    .expect("fictional kubeconfig");
    let args = vec![
        OsString::from("--mcp"),
        OsString::from("--file"),
        file.clone().into_os_string(),
    ];
    let mut child = home
        .command(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the MCP binary starts");
    let mut input = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut output = BufReader::new(stdout);
    let send = |input: &mut std::process::ChildStdin, value: serde_json::Value| {
        writeln!(input, "{}", value).expect("MCP request is sent");
    };
    let receive = |output: &mut BufReader<std::process::ChildStdout>| {
        let mut line = String::new();
        output
            .read_line(&mut line)
            .expect("MCP response is readable");
        serde_json::from_str::<serde_json::Value>(&line).expect("MCP response is JSON")
    };
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}),
    );
    let _ = receive(&mut output);
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":1000,"method":"tools/call","params":{"name":"workspace_read_file","arguments":{"documentId":"FICTIONAL_SECRET_SHOULD_NOT_REFLECT","revision":[]}}}),
    );
    let malformed = receive(&mut output);
    assert!(malformed.get("error").is_some(), "{malformed}");
    assert!(
        !malformed.to_string().contains("FICTIONAL_SECRET"),
        "{malformed}"
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":1001,"method":"tools/call","params":{"name":"workspace_read_file","arguments":{"documentId":{"workspaceId":"unknown","sequence":"999"},"revision":"0"}}}),
    );
    let unknown = receive(&mut output);
    assert!(unknown.get("error").is_some(), "{unknown}");
    let mut file = None;
    for id in 2..=30 {
        send(
            &mut input,
            serde_json::json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"workspace_list_files","arguments":{}}}),
        );
        let response = receive(&mut output);
        let structured = response["result"]["structuredContent"].clone();
        if structured["status"] == "ready"
            && let Some(found) = structured["files"]
                .as_array()
                .and_then(|files| files.first())
        {
            file = Some(found.clone());
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let file = file.expect("workspace document is loaded");
    let document_id = file["id"].clone();
    let revision = file["revision"].clone();
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":1002,"method":"tools/call","params":{"name":"workspace_reveal_file","arguments":{"documentId":document_id.clone(),"revision":revision.clone(),"locationIndex":u64::MAX}}}),
    );
    let out_of_range = receive(&mut output);
    assert!(out_of_range.get("error").is_some(), "{out_of_range}");
    let listed = serde_json::to_string(&file).expect("listed file is JSON");
    assert!(listed.contains("fictional.yaml"), "{listed}");
    assert!(
        !listed.contains(home.root.path().to_str().expect("home path")),
        "{listed}"
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":30,"method":"tools/call","params":{"name":"workspace_read_file","arguments":{"documentId":document_id.clone(),"revision":"0"}}}),
    );
    let stale = receive(&mut output);
    assert!(
        stale.to_string().contains("stale document revision"),
        "{stale}"
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":31,"method":"tools/call","params":{"name":"workspace_read_file","arguments":{"documentId":document_id,"revision":revision,"maxBytes":1}}}),
    );
    let limited = receive(&mut output);
    assert!(limited.to_string().contains("size-limit"), "{limited}");
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":32,"method":"tools/call","params":{"name":"workspace_read_file","arguments":{"documentId":file["id"],"revision":file["revision"]}}}),
    );
    let read = receive(&mut output);
    assert!(!read.to_string().contains("FICTIONAL_TOKEN"), "{read}");
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":33,"method":"tools/call","params":{"name":"workspace_reveal_file","arguments":{"documentId":file["id"],"revision":file["revision"],"locationIndex":0}}}),
    );
    let reveal = receive(&mut output);
    assert!(reveal.to_string().contains("FICTIONAL_TOKEN"), "{reveal}");
    drop(input);
    let mut rest = String::new();
    output
        .read_to_string(&mut rest)
        .expect("MCP output is readable");
    let status = child.wait().expect("the MCP process exits after EOF");
    assert!(status.success(), "status {status:?}");
}

#[test]
fn mcp_file_tools_create_replace_and_reject_unsafe_inputs() {
    let home = Home::new();
    let file = home.root.path().join("fictional.yaml");
    let valid = "apiVersion: v1\nkind: Config\nclusters:\n- name: demo\n  cluster:\n    server: https://example.invalid\nusers:\n- name: demo-user\n  user:\n    token: FICTIONAL_TOKEN\n    exec:\n      apiVersion: client.authentication.k8s.io/v1\n      command: fictional-helper\n      args: [--token, FICTIONAL_ARG]\n      env:\n      - name: TOKEN\n        value: FICTIONAL_ENV\ncontexts:\n- name: demo-context\n  context:\n    cluster: demo\n    user: demo-user\n    namespace: default\n";
    let disk_valid = "apiVersion: v1\nkind: Config\nclusters:\n- name: disk\n  cluster:\n    server: https://disk.example.invalid\nusers: []\ncontexts: []\n";
    std::fs::write(&file, valid).expect("fictional kubeconfig");
    let args = vec![
        OsString::from("--mcp"),
        OsString::from("--file"),
        file.clone().into_os_string(),
    ];
    let mut child = home
        .command(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the MCP binary starts");
    let mut input = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut output = BufReader::new(stdout);
    let send = |input: &mut std::process::ChildStdin, value: serde_json::Value| {
        writeln!(input, "{value}").expect("MCP request is sent");
    };
    let receive = |output: &mut BufReader<std::process::ChildStdout>| {
        let mut line = String::new();
        output
            .read_line(&mut line)
            .expect("MCP response is readable");
        serde_json::from_str::<serde_json::Value>(&line).expect("MCP response is JSON")
    };
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}),
    );
    let _ = receive(&mut output);
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    );
    let mut listed = None;
    for id in 2..=40 {
        send(
            &mut input,
            serde_json::json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"workspace_list_files","arguments":{}}}),
        );
        let response = receive(&mut output);
        let structured = response["result"]["structuredContent"].clone();
        if structured["status"] == "ready"
            && let Some(file) = structured["files"]
                .as_array()
                .and_then(|files| files.first())
        {
            listed = Some(file.clone());
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let listed = listed.expect("workspace document is ready");
    let folder_id = listed["folderId"].clone();
    let document_id = listed["id"].clone();
    let revision = listed["revision"].clone();
    let mut entry = serde_json::json!({
        "workspaceId": document_id["workspaceId"].clone(),
        "documentId": document_id.clone(),
        "revision": revision.clone(),
        "kind": "cluster",
        "index": 0
    });
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":40,"method":"tools/call","params":{"name":"workspace_server_detail","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()},"entry":entry.clone()}}}),
    );
    let detail = receive(&mut output);
    assert!(detail.to_string().contains("example.invalid"), "{detail}");
    let user_entry = serde_json::json!({
        "workspaceId": document_id["workspaceId"].clone(),
        "documentId": document_id.clone(),
        "revision": revision.clone(),
        "kind": "user",
        "index": 0
    });
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":38,"method":"tools/call","params":{"name":"workspace_user_detail","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()},"entry":user_entry.clone()}}}),
    );
    let user_detail = receive(&mut output);
    assert!(
        !user_detail.to_string().contains("FICTIONAL_TOKEN"),
        "{user_detail}"
    );
    assert!(
        !user_detail.to_string().contains("FICTIONAL_ENV"),
        "{user_detail}"
    );
    assert!(
        user_detail.to_string().contains("automatic"),
        "{user_detail}"
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":35,"method":"tools/call","params":{"name":"workspace_user_apply","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()},"target":{"kind":"existing","entry":user_entry.clone()},"draft":{"unsupported":"value"}}}}),
    );
    let user_invalid = receive(&mut output);
    assert!(user_invalid.get("error").is_some(), "{user_invalid}");
    let user_apply_arguments = serde_json::json!({
        "subject": {"id": document_id.clone(), "revision": revision.clone()},
        "target": {"kind": "existing", "entry": user_entry.clone()},
        "draft": {"text": [{"field": "name", "change": {"kind": "set", "value": "renamed-user"}}]}
    });
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":37,"method":"tools/call","params":{"name":"workspace_user_apply","arguments":user_apply_arguments}}),
    );
    let user_applied = receive(&mut output);
    assert_eq!(
        user_applied["result"]["structuredContent"]["kind"], "applied",
        "{user_applied}"
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":34,"method":"tools/call","params":{"name":"workspace_user_apply","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()},"target":{"kind":"existing","entry":user_entry},"draft":{"text":[{"field":"name","change":{"kind":"set","value":"stale-user"}}]}}}}),
    );
    let user_stale = receive(&mut output);
    assert!(
        user_stale.to_string().contains("stale document revision"),
        "{user_stale}"
    );
    let refreshed = {
        send(
            &mut input,
            serde_json::json!({"jsonrpc":"2.0","id":36,"method":"tools/call","params":{"name":"workspace_list_files","arguments":{}}}),
        );
        receive(&mut output)
    };
    let revision = refreshed["result"]["structuredContent"]["files"]
        .as_array()
        .and_then(|files| files.iter().find(|file| file["id"] == document_id))
        .and_then(|file| file["revision"].as_str())
        .expect("user revision is listed")
        .to_owned();
    let context_entry = serde_json::json!({
        "workspaceId": document_id["workspaceId"].clone(),
        "documentId": document_id.clone(),
        "revision": revision.clone(),
        "kind": "context",
        "index": 0
    });
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":50,"method":"tools/call","params":{"name":"workspace_context_detail","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()},"entry":context_entry.clone()}}}),
    );
    let context_detail = receive(&mut output);
    assert!(
        context_detail.to_string().contains("demo-context"),
        "{context_detail}"
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":51,"method":"tools/call","params":{"name":"workspace_context_detail","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()},"entry":entry.clone()}}}),
    );
    let wrong_kind = receive(&mut output);
    assert!(wrong_kind.get("error").is_some(), "{wrong_kind}");
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":52,"method":"tools/call","params":{"name":"workspace_context_apply","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()},"target":{"kind":"existing","entry":context_entry.clone()},"draft":{"namespace":{"kind":"set","value":"changed"}}}}}),
    );
    let context_applied = receive(&mut output);
    assert_eq!(
        context_applied["result"]["structuredContent"]["kind"], "applied",
        "{context_applied}"
    );
    let refreshed = {
        send(
            &mut input,
            serde_json::json!({"jsonrpc":"2.0","id":53,"method":"tools/call","params":{"name":"workspace_list_files","arguments":{}}}),
        );
        receive(&mut output)
    };
    let revision = refreshed["result"]["structuredContent"]["files"]
        .as_array()
        .and_then(|files| files.iter().find(|file| file["id"] == document_id))
        .and_then(|file| file["revision"].as_str())
        .expect("context revision is listed")
        .to_owned();
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":54,"method":"tools/call","params":{"name":"workspace_undo","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()}}}}),
    );
    let undone = receive(&mut output);
    assert_eq!(
        undone["result"]["structuredContent"]["changed"], true,
        "{undone}"
    );
    let undo_revision = undone["result"]["structuredContent"]["subject"]["revision"].clone();
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":55,"method":"tools/call","params":{"name":"workspace_redo","arguments":{"subject":{"id":document_id.clone(),"revision":undo_revision}}}}),
    );
    let redone = receive(&mut output);
    assert_eq!(
        redone["result"]["structuredContent"]["changed"], true,
        "{redone}"
    );
    let revision = redone["result"]["structuredContent"]["subject"]["revision"].clone();
    entry["revision"] = revision.clone();
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":39,"method":"tools/call","params":{"name":"workspace_server_apply","arguments":{"subject":{"id":document_id.clone(),"revision":revision.clone()},"target":{"kind":"existing","entry":entry.clone()},"draft":{"unsupported":"value"}}}}),
    );
    let invalid_field = receive(&mut output);
    assert!(invalid_field.get("error").is_some(), "{invalid_field}");
    let apply_arguments = serde_json::json!({
        "subject": {"id": document_id.clone(), "revision": revision.clone()},
        "target": {"kind": "existing", "entry": entry},
        "draft": {"server": {"kind": "set", "value": "https://changed.invalid"}}
    });
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":41,"method":"tools/call","params":{"name":"workspace_server_apply","arguments":apply_arguments.clone()}}),
    );
    let review = receive(&mut output);
    if review["result"]["structuredContent"]["kind"] == "review" {
        let confirmation = review["result"]["structuredContent"]["confirmation"].clone();
        assert!(!confirmation.is_null(), "{review}");
        let mut confirmed_arguments = apply_arguments;
        confirmed_arguments["confirmation"] = confirmation;
        send(
            &mut input,
            serde_json::json!({"jsonrpc":"2.0","id":42,"method":"tools/call","params":{"name":"workspace_server_apply","arguments":confirmed_arguments}}),
        );
        let applied = receive(&mut output);
        assert_eq!(applied["result"]["structuredContent"]["kind"], "applied");
    } else {
        assert_eq!(
            review["result"]["structuredContent"]["kind"], "applied",
            "{review}"
        );
    }
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{"name":"workspace_list_files","arguments":{}}}),
    );
    let after_apply = receive(&mut output);
    let current_revision = after_apply["result"]["structuredContent"]["files"]
        .as_array()
        .and_then(|files| files.iter().find(|file| file["id"] == document_id))
        .and_then(|file| file["revision"].as_str())
        .expect("server revision is listed")
        .to_owned();
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":43,"method":"tools/call","params":{"name":"workspace_create_file","arguments":{"name":"invalid.yaml","text":"apiVersion: [","storage":"memory"}}}),
    );
    let invalid_create = receive(&mut output);
    assert!(invalid_create.get("error").is_some(), "{invalid_create}");
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":44,"method":"tools/call","params":{"name":"workspace_create_file","arguments":{"name":"memory.yaml","text":valid,"storage":"memory"}}}),
    );
    let created = receive(&mut output);
    assert_eq!(created["result"]["structuredContent"]["storage"], "memory");
    assert!(!home.root.path().join("memory.yaml").exists());
    let created_id = created["result"]["structuredContent"]["documentId"].clone();
    let created_revision = created["result"]["structuredContent"]["revision"].clone();
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":42,"method":"tools/call","params":{"name":"workspace_replace_file","arguments":{"documentId":created_id.clone(),"revision":created_revision.clone(),"text":"apiVersion: v1\nkind: Config\nclusters:\n- name: changed\n  cluster:\n    server: https://example.invalid\nusers: []\ncontexts: []\n"}}}),
    );
    let replaced = receive(&mut output);
    assert_eq!(replaced["result"]["structuredContent"]["changed"], true);
    let replaced_revision = replaced["result"]["structuredContent"]["revision"].clone();
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":43,"method":"tools/call","params":{"name":"workspace_replace_file","arguments":{"documentId":created_id.clone(),"revision":replaced_revision,"text":"apiVersion: v1\nkind: Config\nclusters: [{name: changed, cluster: {server: https://dev.example.invalid:abc}}]\nusers: []\ncontexts: []\n"}}}),
    );
    let semantic_invalid = receive(&mut output);
    assert!(
        semantic_invalid.to_string().contains("validation"),
        "{semantic_invalid}"
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":44,"method":"tools/call","params":{"name":"workspace_list_files","arguments":{}}}),
    );
    let after_invalid = receive(&mut output);
    let unchanged = after_invalid["result"]["structuredContent"]["files"]
        .as_array()
        .and_then(|files| files.iter().find(|file| file["id"] == created_id))
        .expect("created document remains listed");
    assert_eq!(unchanged["revision"], replaced_revision);
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":45,"method":"tools/call","params":{"name":"workspace_replace_file","arguments":{"documentId":created_id,"revision":created_revision,"text":valid}}}),
    );
    let stale = receive(&mut output);
    assert!(
        stale.to_string().contains("stale document revision"),
        "{stale}"
    );
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":46,"method":"tools/call","params":{"name":"workspace_replace_file","arguments":{"documentId":document_id,"revision":current_revision,"text":"apiVersion: ["}}}),
    );
    let invalid = receive(&mut output);
    assert!(invalid.to_string().contains("invalid-yaml"), "{invalid}");
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":47,"method":"tools/call","params":{"name":"workspace_create_file","arguments":{"name":"../unsafe.yaml","text":disk_valid,"storage":"disk","folderId":folder_id}}}),
    );
    let unsafe_name = receive(&mut output);
    assert!(unsafe_name.get("error").is_some(), "{unsafe_name}");
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":48,"method":"tools/call","params":{"name":"workspace_create_file","arguments":{"name":"disk.yaml","text":disk_valid,"storage":"disk","folderId":"unknown-folder"}}}),
    );
    let unknown_folder = receive(&mut output);
    assert!(unknown_folder.get("error").is_some(), "{unknown_folder}");
    send(
        &mut input,
        serde_json::json!({"jsonrpc":"2.0","id":49,"method":"tools/call","params":{"name":"workspace_create_file","arguments":{"name":"disk.yaml","text":disk_valid,"storage":"disk","folderId":folder_id}}}),
    );
    let disk = receive(&mut output);
    assert_eq!(
        disk["result"]["structuredContent"]["storage"], "disk",
        "{disk}"
    );
    assert!(home.root.path().join("disk.yaml").is_file());
    drop(input);
    let mut rest = String::new();
    output
        .read_to_string(&mut rest)
        .expect("MCP output is readable");
    let status = child.wait().expect("the MCP process exits after EOF");
    assert!(status.success(), "status {status:?}");
}
