use super::*;
use crate::files::Files;
use kubesmith_app::commands::{FileSelectionPurpose, FileSubjectDto};
use tauri::{DragDropEvent, WindowEvent};

struct Client {
    app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    workspace: String,
}

impl Client {
    fn new(owner: &WorkspaceOwner) -> Self {
        let start = Instant::now();
        while owner.cache().snapshot().startup != StartupState::Ready {
            assert!(start.elapsed() < WAIT);
            std::thread::sleep(Duration::from_millis(2));
        }
        let workspace = owner.cache().snapshot().workspace_id().token();
        let (app, window) = ipc_window(WorkspaceReadContext::new(
            owner.cache(),
            WorkspaceReadScope::Desktop,
        ));
        assert!(app.manage(Files::new(owner).unwrap()));
        Self {
            app,
            window,
            workspace,
        }
    }

    fn call(&self, command: &str, body: Value) -> Result<Value, Value> {
        invoke(&self.window, command, InvokeBody::Json(body))
    }

    fn submit(&self, action: Value) -> Result<Value, Value> {
        self.call(
            "file_submit",
            json!({"workspaceId":self.workspace, "action":action}),
        )
    }

    fn finish(&self, ticket: Value) -> Result<Value, Value> {
        let start = Instant::now();
        loop {
            let result = self.call("file_poll", ticket.clone())?;
            if result["kind"] != "pending" {
                return Ok(result);
            }
            assert!(start.elapsed() < WAIT);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn run(&self, action: Value) -> Value {
        self.finish(self.submit(action).unwrap()).unwrap()
    }

    fn snapshot(&self) -> Value {
        self.call("workspace_snapshot", json!({})).unwrap()
    }

    fn subject(&self) -> Value {
        let doc = &self.snapshot()["documents"][0];
        json!({"id":doc["id"], "revision":doc["revision"]})
    }

    fn host(&self) -> tauri::State<'_, Files> {
        self.app.state()
    }

    fn event(&self) -> Value {
        let events = self.call("file_event", json!({})).unwrap();
        assert_eq!(events["unix"], cfg!(unix));
        events["event"].clone()
    }

    fn wait_event(&self) -> Value {
        let start = Instant::now();
        loop {
            let event = self.event();
            if !event.is_null() {
                return event;
            }
            assert!(start.elapsed() < WAIT);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn close(&self) {
        self.host().close(self.app.handle());
    }

    fn pick(&self, purpose: FileSelectionPurpose, path: PathBuf) -> String {
        let files = self.host();
        files
            .finish_pick(files.begin_pick().unwrap(), purpose, Ok(Some(vec![path])))
            .unwrap()
            .unwrap()
            .handle
    }
}

#[test]
fn ipc_rejects_bad_envelopes_and_does_not_expose_paste_or_parser_input() {
    let home = Home::new();
    let owner = home.owner();
    let client = Client::new(&owner);
    let marker = "fictional-private-token";
    let safe = |error: Value| {
        assert_eq!(error["kind"], "invalid-input");
        assert_eq!(error.as_object().unwrap().len(), 2);
        assert!(error["message"].is_string());
        assert!(!error.to_string().contains(marker));
    };
    for command in [
        "file_submit",
        "file_poll",
        "file_pick",
        "file_event",
        "file_reset",
    ] {
        for body in [
            json!({"unexpected":marker}),
            json!([marker]),
            json!(marker),
            Value::Null,
        ] {
            safe(client.call(command, body).unwrap_err());
        }
        safe(
            invoke(
                &client.window,
                command,
                InvokeBody::Raw(marker.as_bytes().to_vec()),
            )
            .unwrap_err(),
        );
    }
    safe(
        client
            .submit(json!({"kind":"paste","name":"p","text":[marker]}))
            .unwrap_err(),
    );
    safe(
        client
            .call("file_pick", json!({"kind":"open-files","paths":[marker]}))
            .unwrap_err(),
    );
    safe(client.submit(json!({"kind":"exit"})).unwrap_err());
    let ticket=client.submit(json!({"kind":"paste","name":"memory","text":format!("kind: Config\nusers: [{{name: reader, user: {{token: {marker}}}}}]\n")})).unwrap();
    assert_eq!(ticket["workspaceId"], client.workspace);
    assert!(ticket["ticket"].is_string());
    safe(
        client
            .submit(json!({"kind":"new","name":"busy"}))
            .unwrap_err(),
    );
    safe(
        client
            .call(
                "file_poll",
                json!({"workspaceId":client.workspace,"ticket":marker}),
            )
            .unwrap_err(),
    );
    let opened = client.finish(ticket.clone()).unwrap();
    assert_eq!(opened["kind"], "opened");
    safe(client.call("file_poll", ticket).unwrap_err());
    let snapshot = client.snapshot();
    assert_eq!(snapshot["documents"].as_array().unwrap().len(), 1);
    assert!(!snapshot.to_string().contains(marker));
    assert!(!opened.to_string().contains(marker));
    let mut subject = client.subject();
    for revision in [
        json!("9007199254740993"),
        json!(9007199254740993_u64),
        json!("01"),
        json!(marker),
    ] {
        subject["revision"] = revision;
        safe(
            client
                .call("file_pick", json!({"kind":"save-as", "subject":subject}))
                .unwrap_err(),
        );
        safe(
            client
                .submit(json!({"kind":"save","subject":subject}))
                .unwrap_err(),
        );
    }
    owner.join().unwrap();
}

#[test]
fn one_drop_registers_one_ordered_batch_with_literal_paths() {
    let home = Home::new();
    let paths = vec![
        home.write("dir/a  file.yaml", CONFIG),
        home.write("dir/雪.yaml", CONFIG),
    ];
    let owner = home.owner();
    let client = Client::new(&owner);
    files::window_event(
        client.app.handle(),
        WindowEvent::DragDrop(DragDropEvent::Drop {
            paths: paths.clone(),
            position: tauri::PhysicalPosition::new(0.0, 0.0),
        }),
    );
    let event = client.event();
    assert_eq!(event["kind"], "drop");
    assert_eq!(event["selection"]["paths"], json!(paths));
    assert!(client.event().is_null());
    let handle = &event["selection"]["handle"];
    assert!(
        client
            .submit(json!({"kind":"add-folder","selection":handle}))
            .is_err()
    );
    let preview = client.run(json!({"kind":"preview","selection":handle}));
    assert_eq!(preview["kind"], "preview");
    assert_eq!(preview["files"][0]["path"], json!(paths[0]));
    assert_eq!(preview["files"][1]["path"], json!(paths[1]));
    assert!(
        client.snapshot()["documents"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        client.run(json!({"kind":"cancel","review":preview["review"]}))["kind"],
        "cancelled"
    );
    assert!(
        client
            .submit(json!({"kind":"preview","selection":handle}))
            .is_err()
    );
    client.host().dropped(vec![paths[0].clone(); 33]);
    assert_eq!(client.event()["kind"], "error");
    assert!(client.event().is_null());
    owner.join().unwrap();
}

#[test]
fn cancelled_and_stale_picker_callbacks_cannot_replace_the_active_selection() {
    let home = Home::new();
    let owner = home.owner();
    let client = Client::new(&owner);
    let path = home.write("literal  name", CONFIG);
    let purpose = FileSelectionPurpose::OpenFiles {};
    let selected = client.pick(purpose.clone(), path.clone());
    let files = client.host();
    let active = files.begin_pick().unwrap();
    assert!(files.begin_pick().is_err());
    assert!(
        files
            .finish_pick(active, purpose.clone(), Ok(None))
            .unwrap()
            .is_none()
    );
    let preview = client.run(json!({"kind":"preview","selection":selected}));
    assert_eq!(preview["files"][0]["path"], json!(path));
    let late = files.begin_pick().unwrap();
    let reset = client.call("file_reset", json!({})).unwrap();
    assert_eq!(client.finish(reset).unwrap()["kind"], "reset");
    let current = files.begin_pick().unwrap();
    assert!(
        files
            .finish_pick(late, purpose.clone(), Ok(Some(vec![path.clone()])))
            .unwrap()
            .is_none()
    );
    let valid = files
        .finish_pick(current, purpose.clone(), Ok(Some(vec![path.clone()])))
        .unwrap()
        .unwrap();
    let replacement = client.pick(purpose, path);
    assert!(
        client
            .submit(json!({"kind":"preview","selection":valid.handle}))
            .is_err()
    );
    assert_eq!(
        client.run(json!({"kind":"preview","selection":replacement}))["kind"],
        "preview"
    );
    owner.join().unwrap();
}

#[test]
fn exit_review_survives_lost_poll_and_repeated_quit_until_resolved_once() {
    let home = Home::new();
    let owner = home.owner();
    let client = Client::new(&owner);
    client.run(json!({"kind":"new","name":"unsaved"}));
    let first = client.subject();
    client.run(json!({"kind":"paste","name":"paste","text":CONFIG}));
    client.close();
    client.close();
    let review = client.wait_event();
    assert_eq!(review["kind"], "exit-review");
    assert_eq!(review["protected"].as_array().unwrap().len(), 2);
    assert!(review["protected"].as_array().unwrap().contains(&first));
    client.close();
    assert_eq!(client.event(), review);
    assert!(client.host().begin_pick().is_err());
    let cancel = json!({"kind":"resolve","decision":review["decision"],"answer":"cancel"});
    assert_eq!(client.run(cancel.clone())["kind"], "cancelled");
    assert!(client.event().is_null());
    assert_eq!(client.snapshot()["documents"].as_array().unwrap().len(), 2);
    client.close();
    let review2 = client.wait_event();
    assert_ne!(review2["decision"], review["decision"]);
    assert!(client.submit(cancel).is_err());
    assert_eq!(client.event(), review2);
    let resolve = json!({"kind":"resolve","decision":review2["decision"],"answer":"discard-exit"});
    let ticket = client.submit(resolve.clone()).unwrap();
    client.close();
    assert_eq!(client.finish(ticket).unwrap()["kind"], "exit-granted");
    assert!(!client.host().context.take_exit_grant());
    assert!(client.submit(resolve).is_err());
    assert!(client.call("file_reset", json!({})).is_err());
    let start = Instant::now();
    while !client.host().take_approval() {
        assert!(start.elapsed() < WAIT);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!client.host().take_approval());
    owner.join().unwrap();
}

#[test]
fn reset_revokes_a_pending_exit_and_any_late_client_reply() {
    let home = Home::new();
    let owner = home.owner();
    let client = Client::new(&owner);
    client.run(json!({"kind":"new","name":"unsaved"}));
    client.close();
    let decision = client.wait_event();
    let reset = client.call("file_reset", json!({})).unwrap();
    assert_eq!(client.finish(reset).unwrap()["kind"], "reset");
    assert!(client.event().is_null());
    assert!(
        client
            .submit(
                json!({"kind":"resolve","decision":decision["decision"],"answer":"discard-exit"})
            )
            .is_err()
    );
    let stale = client
        .submit(json!({"kind":"paste","text":CONFIG,"name":"input"}))
        .unwrap();
    let reset = client.call("file_reset", json!({})).unwrap();
    assert!(client.call("file_poll", stale).is_err());
    assert_eq!(client.finish(reset).unwrap()["kind"], "reset");
    assert_eq!(client.snapshot()["documents"].as_array().unwrap().len(), 2);
    assert!(!client.host().context.take_exit_grant());
    owner.join().unwrap();
}

#[test]
fn blocked_save_as_keeps_cached_reads_live_and_failure_cancels_the_queued_quit() {
    let _clock_test = CLOCK_TEST.lock().unwrap();
    let home = Home::new();
    let owner = start_owner(home.load(CommonArgs::default(), None), 10, paused_clock).unwrap();
    let client = Client::new(&owner);
    client.run(json!({"kind":"new","name":"unsaved"}));
    let doc = client.subject();
    let subject: FileSubjectDto = serde_json::from_value(doc.clone()).unwrap();
    let destination = home.path("literal  name");
    let selection = client.pick(
        FileSelectionPurpose::SaveAs { subject },
        destination.clone(),
    );
    let lock = home.write("literal  name.lock", "owned by another writer");
    let (waiting, resume) = pause_next_clock();
    let ticket = client
        .submit(json!({"kind":"save-as","subject":doc,"selection":selection}))
        .unwrap();
    waiting.recv_timeout(WAIT).unwrap();
    client.close();
    client.close();
    assert_eq!(
        client.call("file_poll", ticket.clone()).unwrap()["kind"],
        "pending"
    );
    assert_eq!(client.subject(), doc);
    assert_eq!(
        client
            .call(
                "workspace_changes",
                json!({"workspaceId":client.workspace,"cursor":"0"})
            )
            .unwrap()["workspaceId"],
        client.workspace
    );
    assert!(client.event().is_null());
    resume.send(()).unwrap();
    let error = client.finish(ticket).unwrap_err();
    assert!(error["message"].is_string());
    assert_eq!(fs::read_to_string(lock).unwrap(), "owned by another writer");
    assert!(!destination.exists());
    assert_eq!(client.subject(), doc);
    assert!(client.event().is_null());
    assert!(!client.host().context.take_exit_grant());
    client.close();
    assert_eq!(client.wait_event()["kind"], "exit-review");
    owner.join().unwrap();
}

#[test]
fn save_as_and_export_use_separate_purpose_bound_paths_without_rebinding_export() {
    let home = Home::new();
    let owner = home.owner();
    let client = Client::new(&owner);
    let marker = "fictional-private-token";
    let config = format!("kind: Config\nusers: [{{name: reader, user: {{token: {marker}}}}}]\n");
    client.run(json!({"kind":"paste","name":"incoming","text":config}));
    let doc = client.subject();
    let subject = serde_json::from_value(doc.clone()).unwrap();
    let path = home.path("save  as.yaml");
    let selection = client.pick(FileSelectionPurpose::SaveAs { subject }, path.clone());
    assert!(
        client
            .submit(json!({"kind":"export","subject":doc,"selection":selection}))
            .is_err()
    );
    let saved = client.run(json!({"kind":"save-as","subject":doc,"selection":selection}));
    assert_eq!(saved["kind"], "saved");
    assert_eq!(fs::read_to_string(&path).unwrap(), config);
    let doc = client.subject();
    assert_eq!(saved["revision"], doc["revision"]);
    let subject = serde_json::from_value(doc.clone()).unwrap();
    let export = home.path("export  copy.yaml");
    let selection = client.pick(FileSelectionPurpose::Export { subject }, export.clone());
    let ticket = client
        .submit(json!({"kind":"export","subject":doc,"selection":selection}))
        .unwrap();
    client.close();
    let exported = client.finish(ticket).unwrap();
    assert_eq!(exported["kind"], "exported");
    assert_eq!(exported["path"], json!(export));
    assert!(!fs::read_to_string(export).unwrap().contains(marker));
    assert_eq!(client.snapshot()["documents"][0]["target"], json!(path));
    assert_eq!(client.subject(), doc);
    let start = Instant::now();
    while !client.host().take_approval() {
        assert!(start.elapsed() < WAIT);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!client.host().take_approval());
    owner.join().unwrap();
}

#[test]
fn ipc_never_accepts_positional_arrays_as_document_or_subject_objects() {
    let home = Home::new();
    let owner = home.owner();
    let client = Client::new(&owner);
    client.run(json!({"kind":"new","name":"memory"}));
    let doc = client.subject();
    for raw in [
        json!([doc["id"], doc["revision"]]),
        json!({"id":[doc["id"]["workspaceId"],doc["id"]["sequence"]],"revision":doc["revision"]}),
    ] {
        let reply = client.submit(json!({"kind":"close","subject":raw}));
        assert_eq!(reply.unwrap_err()["kind"], "invalid-input");
        let reply = client.call("file_pick", json!({"kind":"export","subject":raw}));
        assert_eq!(reply.unwrap_err()["kind"], "invalid-input");
    }
    assert_eq!(client.subject(), doc);
    owner.join().unwrap();
}

mod cluster_editor;
mod context_editor;
mod user_editor;
