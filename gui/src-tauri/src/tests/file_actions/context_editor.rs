use super::*;

const MARKER: &str = "fictional-context-token";
const CONFIG: &str = "apiVersion: v1\nkind: Config\n# original\nclusters: [{name: lab, cluster: {server: https://lab.invalid, certificate-authority: /private/fictional-ca}}]\nusers: [{name: reader, user: {token: fictional-context-token}}]\ncontexts:\n- name: reader\n  context: {cluster: lab, user: reader, x-extra: fictional-context-token}\n- name: broken\n  context: {cluster: lab, user: missing}\ncurrent-context: reader\n";

fn safe(error: Value) {
    assert_eq!(error["kind"], "invalid-input");
    assert_eq!(error.as_object().unwrap().len(), 2);
    assert!(error["message"].is_string());
    assert!(!error.to_string().contains(MARKER));
}

fn input(client: &Client) -> (Value, Value, Value, Value) {
    let subject = client.subject();
    let snapshot = client.snapshot();
    let entries = &snapshot["documents"][0]["entries"];
    (
        subject,
        entries["clusters"]["rows"][0]["id"].clone(),
        entries["users"]["rows"][0]["id"].clone(),
        entries["contexts"]["rows"][0]["id"].clone(),
    )
}

fn change(client: &Client) -> Value {
    let (subject, _, _, entry) = input(client);
    json!({"subject":subject,"target":{"kind":"existing","entry":entry},"draft":{"name":"changed"}})
}

#[test]
fn context_ipc_dispatcher_rejects_malformed_envelopes_and_members() {
    let home = Home::new();
    home.write("home/.kube/config", CONFIG);
    let owner = home.owner();
    let client = Client::new(&owner);
    let before = client.snapshot();
    let (subject, server, user, entry) = input(&client);
    let detail = json!({"subject":subject, "entry":entry});
    let links = json!({"subject":subject});
    let apply = change(&client);
    let suggest = json!({"subject":subject,"server":server,"user":user});
    for (command, valid) in [
        ("context_detail", &detail),
        ("context_links", &links),
        ("context_apply", &apply),
        ("context_set_current", &detail),
        ("context_undo", &links),
        ("context_redo", &links),
        ("context_suggest_name", &suggest),
    ] {
        for malformed in [
            json!({"args":valid}),
            json!({"subject":MARKER}),
            json!({"path":MARKER}),
            json!([valid]),
            json!(MARKER),
            Value::Null,
        ] {
            safe(client.call(command, malformed).unwrap_err());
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

    for (path, invalid) in [
        ("/subject", json!([subject["id"], subject["revision"]])),
        (
            "/subject/id",
            json!([subject["id"]["workspaceId"], subject["id"]["sequence"]]),
        ),
        ("/subject/revision", json!(9007199254740993_u64)),
        (
            "/target/entry",
            json!([
                entry["workspaceId"],
                entry["documentId"],
                entry["revision"],
                "context",
                0
            ]),
        ),
        ("/target/entry/kind", json!({"context":null})),
        ("/target/kind", json!(["existing"])),
        ("/draft", json!([])),
        ("/draft", json!({"server":MARKER})),
        ("/draft", json!({"namespace":{"kind":"keep","path":MARKER}})),
        ("/draft", json!({"name":true})),
    ] {
        let mut malformed = apply.clone();
        *malformed.pointer_mut(path).unwrap() = invalid;
        safe(client.call("context_apply", malformed).unwrap_err());
    }
    let mut invalid_pair = suggest;
    invalid_pair["user"] = json!(MARKER);
    safe(
        client
            .call("context_suggest_name", invalid_pair)
            .unwrap_err(),
    );
    assert_eq!(before, client.snapshot());
    owner.join().unwrap();
}

#[test]
fn context_ipc_edit_history_and_linker_use_the_selected_revision_without_saving() {
    let home = Home::new();
    let path = home.write("home/.kube/config", CONFIG);
    let other = CONFIG.replace("name: reader, user:", "name: missing, user:");
    let other_path = home.write("home/.kube/second.yaml", &other);
    let owner = home.owner();
    let client = Client::new(&owner);
    let before = client.snapshot();
    let (original, server, user, first) = input(&client);
    let doc_from = |snapshot: &Value| {
        snapshot["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|doc| doc["id"] == original["id"])
            .unwrap()
            .clone()
    };
    assert_eq!(before["documents"].as_array().unwrap().len(), 2);

    let detail = client
        .call("context_detail", json!({"subject":original,"entry":first}))
        .unwrap();
    let links = client
        .call("context_links", json!({"subject":original}))
        .unwrap();
    assert_eq!(detail["subject"], original);
    assert_eq!(links["subject"], original);
    assert_eq!(detail["relation"], links["contexts"][0]);
    assert_eq!(links["contexts"][1]["user"]["state"]["kind"], "missing");
    assert_eq!(
        links["contexts"][1]["findings"],
        json!([{"field":"user","code":"context-user-not-found"}])
    );
    for reply in [&detail, &links] {
        let reply = reply.to_string();
        assert!(!reply.contains(MARKER));
        assert!(!reply.contains("fictional-ca"));
        assert!(!reply.contains("https://lab.invalid"));
    }
    let suggestion = client
        .call(
            "context_suggest_name",
            json!({"subject":original,"server":server,"user":user}),
        )
        .unwrap();
    assert_eq!(suggestion, json!({"subject":original,"name":"reader-2"}));
    assert_eq!(client.snapshot(), before);

    let apply = json!({"subject":original,"target":{"kind":"new"},
        "draft":{"name":"new  context","server":server,"user":user,
        "namespace":{"kind":"set","value":"research"}}});
    let created = client.call("context_apply", apply.clone()).unwrap();
    assert_eq!(created["kind"], "applied");
    assert_eq!(created["changed"], true);
    let current = client.subject();
    assert_eq!(created["entry"]["revision"], current["revision"]);
    assert_eq!(doc_from(&client.snapshot())["canUndo"], true);
    let changes = client
        .call(
            "workspace_changes",
            json!({
                "workspaceId":before["workspaceId"],"cursor":before["cursor"],
            }),
        )
        .unwrap();
    assert!(changes["batches"].as_array().unwrap().iter().any(|batch| {
        batch["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["kind"] == "document" && event["id"] == original["id"])
    }));

    safe(client.call("context_apply", apply).unwrap_err());
    safe(
        client
            .call("context_links", json!({"subject":original}))
            .unwrap_err(),
    );
    safe(
        client
            .call("context_detail", json!({"subject":current,"entry":first}))
            .unwrap_err(),
    );
    let other_doc = before["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|doc| doc["id"] != original["id"])
        .unwrap();
    let other_user = &other_doc["entries"]["users"]["rows"][0]["id"];
    let mut stale_server = server;
    stale_server["revision"] = current["revision"].clone();
    safe(
        client
            .call(
                "context_suggest_name",
                json!({
                    "subject":current, "server":stale_server, "user":other_user,
                }),
            )
            .unwrap_err(),
    );

    let set = client
        .call(
            "context_set_current",
            json!({"subject":current,"entry":created["entry"]}),
        )
        .unwrap();
    assert_eq!(set["kind"], "applied");
    assert_eq!(set["changed"], true);
    assert_eq!(set["entry"]["revision"], client.subject()["revision"]);
    let graph = |client: &Client| {
        client
            .call("context_links", json!({"subject":client.subject()}))
            .unwrap()
    };
    assert_eq!(graph(&client)["current"]["name"], "new  context");

    let undo = client
        .call("context_undo", json!({"subject":client.subject()}))
        .unwrap();
    assert_eq!(undo["subject"], client.subject());
    assert_eq!(undo["canRedo"], true);
    assert_eq!(graph(&client)["current"]["name"], "reader");
    let undo = client
        .call("context_undo", json!({"subject":client.subject()}))
        .unwrap();
    assert_eq!(undo["canUndo"], false);
    assert_eq!(graph(&client)["contexts"].as_array().unwrap().len(), 2);
    let redo = client
        .call("context_redo", json!({"subject":client.subject()}))
        .unwrap();
    assert_eq!(redo["subject"], client.subject());
    assert_eq!(graph(&client)["contexts"][2]["namespace"], "research");
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(other_path).unwrap(), other);
    owner.join().unwrap();
}

#[test]
fn context_ipc_wait_keeps_cache_reads_available_and_serializes_native_edits() {
    let _clock_test = CLOCK_TEST.lock().unwrap();
    let home = Home::new();
    let path = home.write("home/.kube/config", CONFIG);
    let owner = start_owner(home.load(CommonArgs::default(), None), 10, paused_clock).unwrap();
    let client = Client::new(&owner);
    let before = client.subject();
    let args = change(&client);
    let writer_window = client.window.clone();
    let (waiting, resume) = pause_next_clock();
    let writer =
        std::thread::spawn(move || invoke(&writer_window, "context_apply", InvokeBody::Json(args)));
    waiting.recv_timeout(WAIT).unwrap();

    let (response, read) = mpsc::channel();
    let reader_window = client.window.clone();
    let undo = json!({"subject":before});
    let reader = std::thread::spawn(move || {
        let snapshot = invoke(&reader_window, "workspace_snapshot", InvokeBody::default());
        let overlap = invoke(&reader_window, "context_undo", InvokeBody::Json(undo));
        let _ = response.send((snapshot, overlap));
    });
    let caches = read.recv_timeout(WAIT / 2);
    resume.send(()).unwrap();
    let (snapshot, overlap) = caches.expect("IPC reads and file gate complete while apply waits");
    let snapshot = snapshot.unwrap();
    assert_eq!(snapshot["documents"][0]["revision"], before["revision"]);
    safe(overlap.unwrap_err());
    assert_eq!(writer.join().unwrap().unwrap()["kind"], "applied");
    reader.join().unwrap();
    let changed = client.subject();
    assert_ne!(before, changed);
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
    owner.join().unwrap();
}

#[test]
fn context_ipc_bounds_json_before_decoding() {
    let home = Home::new();
    home.write("home/.kube/config", CONFIG);
    let owner = home.owner();
    let client = Client::new(&owner);
    let before = client.snapshot();
    let malformed = client.call("context_links", json!({})).unwrap_err();
    safe(malformed.clone());
    let mut read = json!({"subject":client.subject()});
    read["subject"]["id"]["workspaceId"] = json!(MARKER);
    let stale = client.call("context_links", read.clone()).unwrap_err();
    assert_ne!(stale, malformed);
    let padding = 8192 - read.to_string().len();
    for extra in [0, 1] {
        read["subject"]["id"]["workspaceId"] =
            json!(format!("{MARKER}{}", "x".repeat(padding + extra)));
        assert_eq!(
            &client.call("context_links", read.clone()).unwrap_err(),
            if extra == 0 { &stale } else { &malformed }
        );
    }

    let mut apply = change(&client);
    apply["draft"] = json!({"namespace":{"kind":"set","value":MARKER}});
    let padding = 8 * 1024 * 1024 - apply.to_string().len();
    for extra in [0, 1] {
        apply["draft"]["namespace"]["value"] =
            json!(format!("{MARKER}{}", "x".repeat(padding + extra)));
        let result = client.call("context_apply", apply.clone());
        if extra == 0 {
            let refused = result.unwrap();
            assert_eq!(refused["kind"], "refused");
            assert_eq!(refused["field"], "namespace");
            assert!(!refused.to_string().contains(MARKER));
        } else {
            assert_eq!(result.unwrap_err(), malformed);
        }
    }
    assert_eq!(before, client.snapshot());
    owner.join().unwrap();
}
