use super::*;

const MARKER: &str = "FICTIONAL_TOKEN";
const INPUT: &str = "kind: Config\nclusters:\n- name: first\n  cluster: {server: https://example.invalid/?FICTIONAL_TOKEN}\n";

fn change(client: &Client) -> Value {
    let subject = client.subject();
    let entry = &client.snapshot()["documents"][0]["entries"]["clusters"]["rows"][0]["id"];
    json!({"subject":subject, "target":{"kind":"existing","entry":entry},
        "draft":{"name":{"kind":"set","value":"second"},"tlsServerName":{"kind":"set","value":"tls.invalid"}}})
}

fn safe(error: Value) {
    assert!(!error.to_string().contains(MARKER));
    assert_eq!(error["kind"], "invalid-input");
    assert!(error["message"].is_string());
    assert_eq!(error.as_object().unwrap().len(), 2);
}

#[test]
fn dispatcher_requires_named_arguments_and_normalizes_failures() {
    let home = Home::new();
    home.write("home/.kube/config", INPUT);
    let owner = home.owner();
    let client = Client::new(&owner);
    let initial = client.snapshot();
    for command in [
        "cluster_detail",
        "cluster_apply",
        "cluster_undo",
        "cluster_redo",
        "cluster_pick_ca",
        "cluster_draft",
        "cluster_close",
    ] {
        for body in [
            json!({"path":MARKER}),
            json!([MARKER]),
            json!(MARKER),
            Value::Null,
        ] {
            safe(client.call(command, body).unwrap_err());
        }
        safe(
            invoke(
                &client.window,
                command,
                InvokeBody::Raw(MARKER.as_bytes().to_vec()),
            )
            .unwrap_err(),
        );
    }
    safe(
        client
            .call("cluster_draft", json!({"active":MARKER}))
            .unwrap_err(),
    );
    safe(
        client
            .call("cluster_close", json!({"discard":true,"force":MARKER}))
            .unwrap_err(),
    );
    let args = change(&client);
    let entry = &args["target"]["entry"];
    let subject = &args["subject"];
    let id = &subject["id"];
    for (field, invalid) in [
        ("subject", json!([id, "1"])),
        (
            "subject",
            json!({"id":[id["workspaceId"],id["sequence"]],"revision":"1"}),
        ),
        ("subject", json!({"id":id,"revision":9007199254740993_u64})),
        (
            "target",
            json!({"kind":"existing","entry":[id["workspaceId"],id,"1","cluster",0]}),
        ),
        ("draft", json!([])),
        (
            "draft",
            json!({"disableCompression":{"kind":"set","value":MARKER}}),
        ),
        ("confirmation", json!([MARKER, []])),
        (
            "confirmation",
            json!({"ticket":MARKER,"effects":[{"server":null}]}),
        ),
    ] {
        let mut malformed = args.clone();
        malformed[field] = invalid;
        safe(client.call("cluster_apply", malformed).unwrap_err());
    }
    let mut detail = json!({"entry":entry,"subject":subject});
    detail["entry"]["kind"] = json!({"cluster":null});
    safe(client.call("cluster_detail", detail).unwrap_err());
    assert_eq!(initial, client.snapshot());
    owner.join().unwrap();
}

#[test]
fn command_group_rejects_stale_requests_and_changes_disk_only_on_save() {
    let home = Home::new();
    let path = home.write("home/.kube/config", INPUT);
    let owner = home.owner();
    let client = Client::new(&owner);
    let args = change(&client);
    let detail = json!({"subject":args["subject"],"entry":args["target"]["entry"]});
    let fields = client.call("cluster_detail", detail.clone()).unwrap();
    assert!(!fields.to_string().contains(MARKER));
    assert_eq!(fields["server"]["kind"], "protected");
    let applied = client.call("cluster_apply", args.clone()).unwrap();
    assert_eq!(applied["kind"], "applied");
    assert_eq!(applied["entry"]["revision"], client.subject()["revision"]);
    safe(client.call("cluster_detail", detail).unwrap_err());
    safe(client.call("cluster_apply", args).unwrap_err());
    let history = json!({"subject":client.subject()});
    let undo = client.call("cluster_undo", history.clone()).unwrap();
    assert_eq!(undo["subject"], client.subject());
    assert_eq!(undo["canRedo"], true);
    safe(client.call("cluster_redo", history).unwrap_err());
    let redo = client
        .call("cluster_redo", json!({"subject":client.subject()}))
        .unwrap();
    assert_eq!(redo["subject"], client.subject());
    assert_eq!(fs::read_to_string(&path).unwrap(), INPUT);
    assert_eq!(
        client.run(json!({"kind":"save","subject":client.subject()}))["kind"],
        "saved"
    );
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("second") && saved.contains("tls.invalid") && saved.contains(MARKER));
    owner.join().unwrap();
}

#[test]
fn exit_waits_for_draft_and_pending_apply_before_reviewing_new_revision() {
    let _clock_test = CLOCK_TEST.lock().unwrap();
    let home = Home::new();
    home.write("home/.kube/config", INPUT);
    let owner = start_owner(home.load(CommonArgs::default(), None), 10, paused_clock).unwrap();
    let client = Client::new(&owner);
    let draft = |active| {
        client
            .call("cluster_draft", json!({"active":active}))
            .unwrap()
    };
    let answer = |discard| client.call("cluster_close", json!({"discard":discard}));
    assert_eq!(draft(true), false);
    safe(answer(true).unwrap_err());
    client.close();
    assert_eq!(draft(true), true);
    assert_eq!(answer(false).unwrap(), Value::Null);
    assert_eq!(draft(true), false);
    let initial = client.subject();
    let save = json!({"kind":"save","subject":initial});
    safe(client.submit(save.clone()).unwrap_err());
    let (waiting, resume) = pause_next_clock();
    let args = change(&client);
    let window = client.window.clone();
    let worker =
        std::thread::spawn(move || invoke(&window, "cluster_apply", InvokeBody::Json(args)));
    waiting.recv_timeout(WAIT).unwrap();
    client.close();
    client.close();
    assert_eq!(client.subject(), initial);
    safe(client.submit(save).unwrap_err());
    safe(client.call("file_reset", json!({})).unwrap_err());
    safe(answer(true).unwrap_err());
    assert!(client.event().is_null());
    resume.send(()).unwrap();
    assert_eq!(worker.join().unwrap().unwrap()["kind"], "applied");
    assert_eq!(draft(false), true);
    assert!(client.event().is_null());
    assert_eq!(answer(true).unwrap(), Value::Null);
    safe(answer(true).unwrap_err());
    let review = client.wait_event();
    assert_ne!(client.subject(), initial);
    assert_eq!(review["protected"], json!([client.subject()]));
    safe(
        client
            .call("cluster_undo", json!({"subject":client.subject()}))
            .unwrap_err(),
    );
    let ticket = client
        .submit(json!({"kind":"resolve","decision":review["decision"],"answer":"cancel"}))
        .unwrap();
    safe(
        client
            .call("cluster_undo", json!({"subject":client.subject()}))
            .unwrap_err(),
    );
    assert_eq!(client.finish(ticket).unwrap()["kind"], "cancelled");
    assert_eq!(
        client
            .call("cluster_undo", json!({"subject":client.subject()}))
            .unwrap()["changed"],
        true
    );
    owner.join().unwrap();
}

#[test]
fn picker_reads_only_bounded_certificates() {
    use crate::picker::read_ca;
    use kubesmith_core::cluster_editor::MAX_PEM_BYTES;
    const CA: &str =
        include_str!("../../../../../crates/kubesmith-core/tests/fixtures/inspect/ca.pem");
    let home = Home::new();
    let limit = format!("{CA}{}", " ".repeat(MAX_PEM_BYTES - CA.len()));
    assert!(read_ca(home.write("literal ca.pem", &limit)).as_deref() == Some(&limit));
    for contents in [&format!("{limit} "), &format!("{CA}\n{MARKER}"), INPUT, ""] {
        assert!(read_ca(home.write("ca.pem", contents)).is_none());
    }
    assert!(read_ca(home.path("missing")).is_none());
    assert!(read_ca(home.path(".")).is_none());
}

#[test]
fn native_close_can_stay_then_discard_before_application_exit() {
    use tauri::RunEvent;
    let home = Home::new();
    let owner = home.owner();
    let Client { app, window, .. } = Client::new(&owner);
    let mut closes = 0;
    let active = || InvokeBody::Json(json!({"active":true}));
    assert_eq!(invoke(&window, "cluster_draft", active()).unwrap(), false);
    let start = Instant::now();
    let result = app.run_return(move |app, event| {
        assert!(start.elapsed() < WAIT);
        match event {
            RunEvent::Ready => window.close().unwrap(),
            RunEvent::WindowEvent {
                event: WindowEvent::CloseRequested { .. },
                ..
            } => {
                files::handle(app, event);
                closes += 1;
                assert_eq!(invoke(&window, "cluster_draft", active()).unwrap(), true);
                assert_eq!(
                    invoke(
                        &window,
                        "cluster_close",
                        InvokeBody::Json(json!({"discard":closes==2}))
                    )
                    .unwrap(),
                    Value::Null
                );
                if closes == 1 {
                    assert_eq!(invoke(&window, "cluster_draft", active()).unwrap(), false);
                    window.close().unwrap();
                }
            }
            RunEvent::ExitRequested { .. } => {
                assert_eq!(closes, 2);
                files::handle(app, event);
            }
            _ => {}
        }
    });
    assert_eq!(result, 0);
    owner.join().unwrap();
}

#[test]
fn dispatcher_limits_compact_json_before_decoding_command_arguments() {
    let home = Home::new();
    home.write("home/.kube/config", INPUT);
    let owner = home.owner();
    let client = Client::new(&owner);
    let initial = client.snapshot();
    let args = change(&client);
    let invalid = client.call("cluster_apply", json!({})).unwrap_err();
    safe(invalid.clone());
    let mut history = json!({"subject":args["subject"]});
    history["subject"]["id"]["workspaceId"] = json!(MARKER);
    let stale = client.call("cluster_undo", history.clone()).unwrap_err();
    assert_ne!(invalid, stale);
    let padding = 8192 - history.to_string().len();
    for command in ["cluster_undo", "cluster_redo"] {
        for extra in [0, 1] {
            history["subject"]["id"]["workspaceId"] =
                json!(format!("{MARKER}{}", "x".repeat(padding + extra)));
            let error = client.call(command, history.clone()).unwrap_err();
            assert_eq!(&error, if extra == 0 { &stale } else { &invalid });
        }
    }
    let mut detail = json!({"subject":args["subject"],"entry":args["target"]["entry"]});
    for field in [
        "/subject/id/workspaceId",
        "/entry/documentId/workspaceId",
        "/entry/workspaceId",
    ] {
        *detail.pointer_mut(field).unwrap() = json!("x".repeat(3000));
    }
    assert_eq!(client.call("cluster_detail", detail).unwrap_err(), invalid);

    let mut apply = args;
    apply["draft"] =
        json!({"certificateAuthorityData":{"kind":"set","value":{"kind":"pem","value":MARKER}}});
    let padding = 8 * 1024 * 1024 - apply.to_string().len();
    for extra in [0, 1] {
        let value = format!(
            "{MARKER}{}{}",
            "\n".repeat(padding / 2),
            "x".repeat(padding % 2 + extra)
        );
        apply["draft"]["certificateAuthorityData"]["value"]["value"] = Value::String(value);
        let reply = client.call("cluster_apply", apply.clone());
        if extra == 0 {
            assert_eq!(reply.unwrap()["kind"], "refused");
        } else {
            assert_eq!(reply.unwrap_err(), invalid);
        }
    }
    assert_eq!(initial, client.snapshot());
    owner.join().unwrap();
}
